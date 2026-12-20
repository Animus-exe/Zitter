// Decorations belong to an already identified account. No avatar link,
// image ID or check mark supplies an identity to the account reader.
const painted = node => {
  if (!inView(node)) return false;
  const r = node.getBoundingClientRect();
  let x = Math.max(0, r.left), y = Math.max(0, r.top);
  let right = Math.min(innerWidth, r.right), bottom = Math.min(innerHeight, r.bottom);
  for (let el = node.parentElement; el; el = el.parentElement) {
    const css = getComputedStyle(el);
    if (css.visibility !== 'visible' || css.opacity === '0' || css.display === 'none') return false;
    if (css.overflowX === 'visible' && css.overflowY === 'visible') continue;
    const box = el.getBoundingClientRect();
    if (css.overflowX !== 'visible') {
      x = Math.max(x, box.left);
      right = Math.min(right, box.right);
    }
    if (css.overflowY !== 'visible') {
      y = Math.max(y, box.top);
      bottom = Math.min(bottom, box.bottom);
    }
    if (x >= right || y >= bottom) return false;
  }
  return true;
};

const verified = (root, expected) => {
  if (!root) return false;
  const badges = root.querySelectorAll('[data-testid="icon-verified"],svg[aria-label="Verified account" i]');
  return Array.from(badges).filter(icon => {
    if (!visible(icon) || !painted(icon) ||
        icon.closest('[role="menu"],[role="tooltip"],[data-testid="tweetText"]')) return false;
    const a = icon.closest('a[href]');
    return !expected || !a || a.origin === location.origin && !a.username && !a.password &&
      a.pathname.replace(/\/$/,'').toLowerCase() === '/' + expected.toLowerCase();
  }).length === 1;
};

const accountAvatar = () => {
  const owner = handle.toLowerCase();
  const excluded = 'article,[role="article"],aside,blockquote,[role="complementary"],' +
    '[role="menu"],[role="listbox"],[role="dialog"],[role="tooltip"],[role="feed"],' +
    '[data-testid="UserCell"],[data-testid="sidebarColumn"],[contenteditable]';
  const ownLink = a => a && a.origin === location.origin && !a.username && !a.password &&
    !a.search && !a.hash && a.pathname.replace(/\/$/,'').toLowerCase() === '/' + owner;
  const picture = (root, requireOwner) => {
    const urls = new Set();
    for (const img of root.querySelectorAll('img[src*="/profile_images/"]')) {
      if (img.closest(excluded)) continue;
      const a = img.closest('a[href]');
      const badge = img.closest('[data-testid^="UserAvatar-Container-"]');
      if (a && !ownLink(a) || badge && badge.dataset.testid.toLowerCase() !== 'useravatar-container-' + owner ||
          requireOwner && !a && !badge) continue;
      const url = image(img, 'profile_images');
      if (url && painted(img)) urls.add(url);
    }
    return urls.size === 1 ? urls.values().next().value : null;
  };
  // The switcher can contain a hidden image for the previous account.
  const switcher = user && picture(user, false);
  if (switcher) return switcher;
  if (identity.nav) {
    const links = Array.from(identity.nav.querySelectorAll('a[href]')).filter(a =>
      ownLink(a) && identity.shell(a) && a.closest('nav,[role="navigation"]') === identity.nav);
    const portrait = links.length === 1 && picture(links[0], true);
    if (portrait) return portrait;
  }
  // Compact layouts may show the only avatar in the Home composer.
  // Never inspect the editor's text or infer ownership from proximity.
  if (path !== '/home' || columns.length !== 1 ||
      shown('dialog[open],[role="dialog"],[aria-modal="true"],[role="menu"]').length) return null;
  const editors = Array.from(column.querySelectorAll(
    'textarea,[role="textbox"][contenteditable="true"],[role="textbox"][contenteditable="plaintext-only"]'))
    .filter(el => visible(el) && painted(el) && !el.parentElement.closest(excluded) &&
      !el.closest('[role="search"],nav,[role="navigation"]'));
  if (editors.length !== 1) return null;
  const editor = editors[0];
  const marker = editor.closest('[data-testid^="tweetTextarea_"]');
  const hint = (editor.getAttribute('aria-label') || editor.getAttribute('placeholder') || '').trim();
  if (marker ? marker.dataset.testid !== 'tweetTextarea_0' :
      !/^(?:(?:post|tweet) text|what[’']s happening\??)$/i.test(hint)) return null;
  for (let box = editor.parentElement; box && box !== column; box = box.parentElement) {
    if (box.querySelector('article,[role="article"],[role="feed"],[role="region"],aside,nav')) break;
    if (box.querySelector('img[src*="/profile_images/"]')) return picture(box, true);
    if (box.matches('form')) break;
  }
  return null;
};

// Decorative portraits can be excluded from the accessibility tree while
// still being painted. Bind them to a separately verified author, never
// use a portrait to establish account or post identity.
const bylinePortrait = (root, expected, own, homePost = false) => {
  const key = expected.toLowerCase();
  const found = new Set();
  for (const img of root.querySelectorAll('img[src^="https://pbs.twimg.com/profile_images/"]')) {
    const a = img.closest('a[href]');
    const badge = img.closest('[data-testid^="UserAvatar-Container-"]');
    if (img.closest('[hidden],[inert],[role="menu"],[role="tooltip"],[data-testid="tweetText"],[data-testid="socialContext"]') ||
        a && (a.origin !== location.origin || a.username || a.password ||
          a.pathname.replace(/\/$/,'').toLowerCase() !== '/' + key) ||
        badge && badge.dataset.testid.toLowerCase() !== 'useravatar-container-' + key) continue;
    const anchor = a || badge;
    const bound = anchor && root.contains(anchor) && own(anchor);
    if (!own(img) && !bound) continue;
    const src = image(img, 'profile_images', bound, homePost && bound ? root : null);
    if (src) found.add(src);
  }
  return found.size === 1 ? found.values().next().value : null;
};
