// Run only after the signed-in navigation and route are checked. A profile
// can start with somebody else's repost or have no posts at all. Never use
// an article, hover card, recommendation, or the account menu as its header.
const readProfile = (column, requested, controlOnly = false) => {
  const target = requested.toLowerCase();
  const excluded = 'article,[role="article"],blockquote,aside,[role="dialog"],[data-testid="tweet"],[data-testid="UserCell"],[data-testid="sidebarColumn"]';
  const inHeader = node => {
    if (node.closest(excluded)) return false;
    for (let el = node.parentElement; el; el = el.parentElement) {
      const s = getComputedStyle(el);
      if (s.opacity === '0' || s.display === 'none' || s.visibility !== 'visible') return false;
    }
    return true;
  };
  const shown = node => visible(node) && inHeader(node);
  const all = (selector, root = column) => Array.from(root.querySelectorAll(selector)).filter(shown);
  const only = list => list.length === 1 ? list[0] : null;
  const after = (a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
  const local = all('a[href]').filter(a => a.origin === location.origin && !a.username && !a.password &&
    !a.closest('[data-testid="UserDescription"],[data-testid="UserUrl"]'));
  const links = kind => local.filter(a => a.pathname.toLowerCase() === '/' + target + '/' + kind);
  const following = only(links('following'));
  const followers = only(links('followers').concat(links('verified_followers')));
  const titles = all('[data-testid="UserName"]');
  if (titles.length > 1) return 'conflict';
  let title = titles[0];
  let identityLine;
  const tag = '@' + target;
  const lines = el => richText(el, 256).split(/\n+/).map(s => s.trim()).filter(Boolean);
  if (!title) {
    // In the layout without testing attributes require both profile-specific
    // relationship links and the literal handle on its own line above them.
    if (!following || !followers) return null;
    // In the current layout the heading, handle and counts can be siblings.
    // Do not treat the whole column (including the bio) as the identity.
    const heading = only(all('h1,[role="heading"][aria-level="1"]').filter(el =>
      after(el, following) && after(el, followers) && !el.closest('a,nav,button,[role="button"]')));
    // A linked mention can be the only text inside a bio wrapper. Neither
    // the link nor its wrapper is the profile's standalone account line.
    const interactive = 'a,[role="link"],button,[role="button"]';
    const handles = Array.from(column.querySelectorAll('span,div,bdi')).filter(el =>
      (!heading || (after(heading, el) && !heading.contains(el))) &&
      after(el, following) && after(el, followers) &&
      !el.closest(interactive + ',[data-testid="UserDescription"]') && !el.querySelector(interactive) &&
      /^@[a-z0-9_]{1,15}$/i.test(label(el)) && shown(el));
    const leaf = only(handles.filter(el => !handles.some(c => c !== el && el.contains(c))));
    if (!leaf || label(leaf).toLowerCase() !== tag) return null;
    if (heading) {
      title = heading;
      identityLine = leaf;
    } else {
      for (let el = leaf.parentElement; el && el !== column; el = el.parentElement) {
        if (el.contains(following) || el.contains(followers)) break;
        if (lines(el).length > 1) {
          title = el;
          break;
        }
      }
    }
    if (!title) return null;
  }
  const names = identityLine ? [lines(title)[0], label(identityLine)] : lines(title);
  if (!names[0]) return null;
  // A display name can itself look like another person's handle. Only
  // the account line beneath that name identifies the viewed profile.
  const tags = names.slice(1).filter(s => /^@[a-z0-9_]{1,15}$/i.test(s));
  if (tags.length !== 1 || tags[0].toLowerCase() !== tag) return 'conflict';
  const handle = tags[0].slice(1);
  const name = names[0];
  const follow = profileControl(column, title, target, shown, following, followers);
  if (controlOnly) return {handle, name, title, identityLine, follow};
  const between = node => after(title, node) && (!following || after(node, following))
    && (!followers || after(node, followers));
  const info = selector => only(all(selector).filter(between));
  const bio = info('[data-testid="UserDescription"]') ||
    info('div[lang][dir]:not([role])');
  const place = info('[data-testid="UserLocation"]') || info('[aria-label="Location"]');
  const date = info('[data-testid="UserJoinDate"]') ||
    only(all('span').filter(el => between(el) && !bio?.contains(el) && !el.closest('a') &&
      /^Joined [\p{L}.]+ [0-9]{4}$/u.test(label(el))));
  const imageIn = (root, dir) => root && only(Array.from(root.querySelectorAll('img[src*="/' + dir + '/"]'))
    .filter(inHeader).map(img => image(img, dir)).filter(Boolean));
  const imageFor = (kind, dir) => {
    const link = only(links(kind));
    if (!link || !after(link, title)) return null;
    return imageIn(link, dir);
  };
  // X can use a named avatar container instead of a photo link.
  const avatar = only(all('[data-testid^="UserAvatar-Container-"]').filter(el =>
    el.dataset.testid.toLowerCase() === 'useravatar-container-' + target && after(el, title)));
  const total = el => el && after(title, el) ? label(el, 64) : null;
  // The fixed profile title repeats the display name beside the account
  // total. Never treat a post, recommendation, bio or another heading's
  // count as the number of posts on this profile.
  const headline = only(all('h1,h2,[role="heading"]').filter(el =>
    !el.contains(title) && after(el, title) && label(el, 256) === name));
  let post_count = null;
  if (headline) {
    for (let el = headline; el.parentElement && el.parentElement !== column;
        el = el.parentElement) {
      const parent = el.parentElement;
      if (parent.contains(title) || parent.querySelector('article,[role="article"],[data-testid="UserDescription"]')) break;
      const count = only(Array.from(parent.children).filter(sibling =>
        sibling !== el && after(el, sibling) && shown(sibling) &&
        !sibling.matches('a,button,[role="button"]') && !sibling.querySelector('a,button,[role="button"]') &&
        /^[0-9][\d.,\u00a0\u202f]*[kmb]? posts?$/i.test(label(sibling, 64))));
      if (count) { post_count = label(count, 64); break; }
    }
  }
  // Restrict links to the dedicated website field. Preserve the literal
  // address for the Rust reader to compare with the displayed label.
  const site = info('[data-testid="UserUrl"]');
  const link = site?.matches('a[href]') ? site : site && only(all('a[href]',site));
  let website = null;
  if (link && !link.closest('button,form,[role="button"],[data-testid="UserDescription"]') &&
      !link.querySelector('a,button,[role="button"]') && !link.username && !link.password) {
    const href = link.getAttribute('href') || '';
    if (href.length <= 2048 && /^(?:https:\/\/|\/(?!\/))/.test(href)) {
      const hint = link.getAttribute('title');
      website = {label:label(link,257), href};
      if (hint && hint.length <= 2048 && /^https:\/\/t\.co\/[a-z0-9]+$/i.test(href) &&
          hint.startsWith('https://')) website.title = hint;
    }
  }
  return {
    handle, name, website, post_count, follow: follow?.relation || null,
    follows_you: !!only(all('[data-testid="userFollowIndicator"]', title)),
    verified: all('[data-testid="icon-verified"],svg[aria-label="Verified account"]', title).length === 1,
    bio: bio ? richText(bio, 1024) : null,
    location: label(place), joined: label(date, 96),
    following: total(following), followers: total(followers),
    avatar: imageFor('photo', 'profile_images') || imageIn(avatar, 'profile_images'),
    banner: imageFor('header_photo', 'profile_banners')
  };
};
