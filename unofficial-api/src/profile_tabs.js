// A profile timeline can recycle its header while it pages. Keep only the
// verified route, owner and weak DOM identity, never post contents or media.
const profileSlot = Symbol.for('dev.zitter.profile-tab');
const previousProfile = globalThis[profileSlot];
if (previousProfile) delete globalThis[profileSlot];

const readProfileTab = () => {
  if (shown('dialog[open],[role="dialog"],[aria-modal="true"]').length) return null;
  const target = tab[1].toLowerCase();
  const owner = account.handle.toLowerCase() + ':' + account.id;
  const outside = 'aside,[role="complementary"],[role="dialog"],form,[data-testid="sidebarColumn"],' +
    '[data-testid="UserCell"],[data-testid="UserDescription"],[data-testid="placementTracking"],' +
    '[data-testid="promotedIndicator"],[hidden],[inert],[aria-hidden="true"],' + quoteSelector;
  const shownHere = el => {
    if (!visible(el) || el.closest(outside)) return false;
    const box = el.getBoundingClientRect();
    for (let p = el.parentElement; p; p = p.parentElement) {
      const style = getComputedStyle(p);
      if (style.opacity === '0') return false;
      if (style.overflowY !== 'visible') {
        const clip = p.getBoundingClientRect();
        if (box.bottom <= clip.top || box.top >= clip.bottom) return false;
      }
      if (p === column) break;
    }
    return true;
  };
  const all = (root, selector) => Array.from(root.querySelectorAll(selector)).filter(shownHere);
  const local = a => a && a.origin === location.origin && !a.username && !a.password;
  const before = (a, b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
  const scoped = el => !el.closest(articleSelector + ',[role="tabpanel"],[role="feed"],[role="grid"]');
  const tabs = all(column, '[role="tab"],nav a[aria-current],[role="tablist"] a[aria-selected]').filter(scoped);
  const selected = tabs.filter(el => el.getAttribute('aria-selected') === 'true' ||
    ['page','true'].includes(el.getAttribute('aria-current')));
  const current = selected[0];
  if (tabs.length) {
    if (selected.length !== 1 || current.getAttribute('aria-selected') === 'false') return null;
    const link = current.closest('a[href]') || one(current, 'a[href]');
    if (!local(link) || link.search || link.hash || link.pathname.toLowerCase() !== path.toLowerCase()) return null;
  }
  const panels = all(column, '[role="tabpanel"]').filter(el => !el.closest(articleSelector));
  if (panels.length > 1) return null;
  const controls = current?.getAttribute('aria-controls');
  const panel = controls ? document.getElementById(controls) : panels[0];
  if (controls && (!panel || !column.contains(panel) || !shownHere(panel) ||
      panels.length && panel !== panels[0])) return null;
  const area = panel || column;
  const regions = all(area, '[role="feed"],[role="grid"],[role="region"],section[aria-labelledby],section[aria-label]')
    .filter(el => !el.closest(articleSelector) && (!current || before(current, el)) &&
      el.querySelector(articleSelector + ',a[href*="/status/"],[data-testid="emptyState"],[role="progressbar"]'));
  // A second visible feed, e.g. a suggested timeline, is not a continuation.
  const outer = regions.filter(el => !regions.some(other => other !== el && other.contains(el)));
  if (outer.length > 1) return null;
  const root = outer[0] || area;
  const title = threadLabel(root.getAttribute('aria-label'));
  if (/suggested|recommend|who to follow|you might like|more posts/.test(title)) return null;
  const prior = previousProfile;
  let moved = window.scrollY > 0;
  for (let el = root; el && !moved; el = el.parentElement) moved = el.scrollTop > 0;
  const continued = moved && prior?.path === path && prior.owner === owner &&
    prior.column.has(column) && prior.root.has(root);
  const empty = all(area, '[data-testid="emptyState"],[data-testid="protectedAccount"]').length > 0;
  if ((!details || !current) && !continued && !(details && empty && !tabs.length)) return null;
  const pending = root.matches('[aria-busy="true"]') || all(area, 'progress,[role="progressbar"],[aria-busy="true"]')
    .some(el => !el.closest(articleSelector));
  // Fail closed if the old profile's shell is still present while its
  // replacement is loading, even if X has already selected the new route.
  if (details && details.handle.toLowerCase() !== target) return null;
  const boundary = all(root, 'h1,h2,h3,[role="heading"]').find(el =>
    !el.closest(articleSelector) && /^(who to follow|you might like|discover more|more posts|suggested posts|recommended for you)$/i.test(label(el)));
  const within = el => !empty && shownHere(el) && (!current || before(current, el)) &&
    (!boundary || before(el, boundary)) &&
    !el.closest('header,nav,[role="navigation"],[role="tablist"]');
  const article = (row, meta) => {
    if (!within(row) || !meta.status?.[2] || !meta.link ||
        tab[2] !== 'likes' && meta.handle.toLowerCase() !== target) return false;
    if ([row.dataset.tweetId, row.dataset.statusId].some(id => id && id !== meta.status[2])) return false;
    if (meta.test('promotedIndicator') || meta.test('placementTracking')) return false;
    return !Array.from(row.querySelectorAll('span,[aria-label]')).some(el =>
      meta.own(el) && !meta.content?.contains(el) && !el.closest('a,button,[role="button"]') &&
      /^(ad|promoted|sponsored|advertisement)$/i.test((el.getAttribute('aria-label') || el.innerText || '').trim()) && visible(el));
  };
  const tiles = () => {
    const result = new Map();
    for (const img of root.querySelectorAll('img')) {
      if (result.size >= 24) break;
      if (!within(img) || img.closest(articleSelector + ',[data-testid="tweetText"],[data-testid="UserName"]')) continue;
      const src = img.currentSrc || img.src;
      if (!src || src.length > 2048 ||
          !/^https:\/\/pbs\.twimg\.com\/(?:media|ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb)\//.test(src)) continue;
      // X sometimes uses an overlay link next to the image. Only take a
      // single unambiguous permalink inside that individual grid cell.
      let link = img.closest('a[href]');
      if (!link) {
        const cell = img.closest('li,[role="listitem"],[role="gridcell"],[data-testid="mediaGridItem"]');
        if (!cell || !root.contains(cell)) continue;
        const candidates = all(cell, 'a[href*="/status/"]');
        if (candidates.length !== 1) continue;
        link = candidates[0];
      }
      if (!local(link) || !root.contains(link) || link.search || link.hash) continue;
      const status = link.pathname.match(/^\/(\w{1,15})\/status\/([1-9]\d{15,19})(?:\/(photo|video)\/[1-4])?$/);
      if (!status || status[1].toLowerCase() !== target) continue;
      const [, handle, id, kind] = status;
      const video = !src.startsWith('https://pbs.twimg.com/media/') || kind === 'video';
      if (kind === 'photo' && video) continue;
      const item = result.get(id) || {id, handle, photos:[]};
      if (video) item.poster ||= src;
      else addPhoto(item.photos, img, src);
      const caption = [img.alt, img.title, link.title, link.getAttribute('aria-label')]
        .map(value => value?.trim()).find(s => s && !/^(?:image|photo|video|media|gif)(?: \d+)?$/i.test(s));
      if (caption) item.caption ||= Array.from(caption).slice(0,1000).join('');
      result.set(id,item);
    }
    return Array.from(result.values());
  };
  globalThis[profileSlot] = {path, owner, column:new WeakSet([column]), root:new WeakSet([root])};
  return {root, pending, article, tiles};
};
