// An ellipsis or the words "Show more" in a post aren't evidence that X
// abbreviated it. Only accept a visible control tied to this post's body.
const postDisclosure = (row, {content, own, handle, status}) => {
  if (!content) return;
  const marker = '[data-testid="tweet-text-show-more-link"]';
  const candidates = row.querySelectorAll(marker + ',[data-testid="tweetText"] :is(button,[role="button"],a[href*="/status/"])');
  for (const el of candidates) {
    if (!own(el) || !visible(el) || el.closest('nav,form,[role="group"],[role="menu"]')) continue;
    if (!content.contains(el) && !content.parentElement?.contains(el)) continue;
    if (!el.matches(marker) && !/^(show|read) more$/i.test((el.innerText || '').trim())) continue;
    const link = el.closest('a[href]');
    if (link) {
      if (!status || link.origin !== location.origin || link.username || link.password || link.search || link.hash) continue;
      const path = link.pathname.toLowerCase().replace(/^\/i\/web\/status\//, '/i/status/');
      if (path !== '/' + handle.toLowerCase() + '/status/' + status[2] && path !== '/i/status/' + status[2]) continue;
    }
    return el;
  }
};

// Keep the rendered text and its anchor offsets in the same traversal.
// Searching innerText for a label cannot distinguish repeated short URLs,
// or even separate a real link from an identical piece of plain text.
const readPostBody = ({content:root, own}, more) => {
  if (!root) return {text:''};
  // innerText on a hidden root can fall back to its unrendered textContent.
  for (let node = root; node && !node.matches(articleSelector); node = node.parentElement) {
    if (node.matches('button,form,[role="button"],[hidden],[inert],[aria-hidden="true"]')) return {text:''};
    const style = getComputedStyle(node);
    if (style.display === 'none' || style.visibility !== 'visible' || style.opacity === '0') return {text:''};
  }
  const ignored = 'script,style,svg,button,[role="button"],input,textarea,select,form,nav,' +
    '[role="menu"],[role="menuitem"],[contenteditable="true"],[hidden],[inert],[aria-hidden="true"],' +
    articleSelector + ',' + quoteSelector;
  const anchor = 'a,[role="link"]';
  if (!more && !root.querySelector(anchor + ',' + ignored + ',[style]')) return {text:body(root)};
  let text = '', visited = 0, unsafe = false, overflow = false;
  const spans = [];
  const rendered = node => {
    if (!visible(node) || !own(node)) return false;
    const r = node.getBoundingClientRect();
    let l = Math.max(0,r.left), t = Math.max(0,r.top);
    let h = Math.min(innerHeight,r.bottom), w = Math.min(innerWidth,r.right);
    for (let el = node.parentElement; el; el = el.parentElement) {
      const style = getComputedStyle(el);
      if (style.opacity === '0' || style.visibility !== 'visible' || style.display === 'none') return false;
      if (style.overflowX === 'visible' && style.overflowY === 'visible') continue;
      const box = el.getBoundingClientRect();
      if (style.overflowX !== 'visible') { l = Math.max(l,box.left); w = Math.min(w,box.right); }
      if (style.overflowY !== 'visible') { t = Math.max(t,box.top); h = Math.min(h,box.bottom); }
    }
    return t < h && l < w;
  };
  const visit = (el, depth, inLink, whitespace) => {
    if (el === more) return;
    if (++visited > 4096 || depth > 24 || text.length > 75000) { unsafe = true; return; }
    if (el.nodeType === Node.TEXT_NODE) {
      let part = el.nodeValue.slice(0,75001);
      if (whitespace === 'normal' || whitespace === 'nowrap') {
        part = part.replace(/[ \f\n\r\t]+/g,' ');
        if ((!text || /[ \n]$/.test(text)) && part.startsWith(' ')) part = part.slice(1);
      }
      text += part;
      return;
    }
    if (el.nodeType !== Node.ELEMENT_NODE || (el !== root && el.matches(ignored))) return;
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.visibility !== 'visible' || style.opacity === '0') return;
    if (el.tagName === 'IMG') { text += inlineEmoji(el); return; }
    if (el.tagName === 'BR') { text += '\n'; return; }
    const block = el !== root && el.matches('div,p,li') && !style.display.startsWith('inline');
    if (block && text && !text.endsWith('\n')) text += '\n';
    const start = text.length, link = !inLink && el !== root && el.matches(anchor);
    for (const child of el.childNodes) {
      visit(child,depth+1,inLink || link,style.whiteSpace);
      if (unsafe) return;
    }
    if (link && start < text.length) {
      // Even an unusable link reserves its text: the plaintext scanner must
      // never reinterpret a misleading, nested or clipped anchor as a link.
      const usable = el.matches('a[href]') && !el.querySelector(anchor + ',button,[role="button"],form') &&
        rendered(el) && !el.username && !el.password;
      if (spans.length < 64) spans.push({start,end:text.length,el:usable ? el : null});
      else overflow = true;
    }
    if (block && !text.endsWith('\n')) text += '\n';
  };
  visit(root,0,false,'normal');
  if (unsafe) return {text:'',anchors:false};
  const offset = text.length - text.trimStart().length;
  const visibleText = Array.from(text.trim()).slice(0,25000).join('');
  if (overflow) return {text:visibleText,anchors:false};
  const anchors = [];
  let budget = 16384;
  for (const span of spans) {
    const start = Math.max(0,span.start - offset);
    const end = Math.min(visibleText.length,span.end - offset);
    if (end <= start) continue;
    const record = {start,end};
    anchors.push(record);
    if (!span.el || end < span.end - offset || end - start > 2048) continue;
    const raw = span.el.getAttribute('href');
    if (!raw || raw.length > 2048 || !/^(?:https:\/\/|\/(?!\/))/.test(raw) ||
        /[\s\\\u0000-\u001f\u007f]/.test(raw)) continue;
    const href = raw.startsWith('/') ? location.origin + raw : raw;
    const title = /^https:\/\/t\.co\/[a-zA-Z0-9]+$/.test(href) ? span.el.getAttribute('title') : null;
    const label = visibleText.slice(start,end);
    if (label.length + href.length > budget) continue;
    budget -= label.length + href.length;
    Object.assign(record,{label,href});
    if (title && title.length <= Math.min(2048,budget) &&
        /^https:\/\/[^\s\\@/?#]+(?:[/?#][^\s\\]*)?$/.test(title)) {
      record.title = title;
      budget -= title.length;
    }
  }
  return {text:visibleText, anchors};
};
