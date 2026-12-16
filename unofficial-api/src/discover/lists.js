// Directory, list search and timeline reads only use their visible primary
// column. A List is addressed by its permalink, never by a display name.
const listRoute = /^\/i\/lists\/[1-9]\d{0,19}$/;
const listLink = a => local(a) && !a.search && !a.hash && listRoute.test(a.pathname);
const listCell = '[data-testid="listCell" i],[data-testid="cellInnerDiv"],[role="listitem"],li,div[role="link"]';
const listSearch = wanted.searchParams.get('f') === 'list';
const promotion = '[data-promoted="true"],[data-testid="promotedTweet"],' +
  '[data-testid="AdBehaviorWrapper"],[data-testid="placementTracking"]';
const sponsored = el => {
  if (el.closest(promotion) || el.querySelector(promotion)) return true;
  return all(el,'[aria-label],span').some(tag => !tag.closest('div[lang],[data-testid="tweetText"]') &&
    /^(?:ad|sponsored|promoted|promoted by .+|anuncio|publicité|anzeige|広告|광고|广告|إعلان)$/iu.test(
      (tag.getAttribute('aria-label') || tag.innerText || '').trim()) && visible(tag));
};

// Keep named sections independent. The "Discover new Lists" section can
// sit *between* pinned lists and other lists. Its heading can also remain
// mounted above the viewport during a page-down.
const listScope = () => {
  const section = 'section,[role="region"],[role="feed"],[role="list"]';
  const scope = section + ',div[aria-label]';
  const headings = 'h1,h2,h3,[role="heading"]' + (directory || listSearch ? ',span' : '');
  const exclude = ignored + ',' + articleSelector + ',a[href],button,[hidden],[inert],[aria-hidden="true"]';
  const kind = text => {
    const s = (text || '').trim().replace(/^timeline:\s*/i, '').toLowerCase();
    if (/^(?:(?:your|my|pinned|owned|followed|saved) lists|lists you (?:own|follow)|tus listas|listas fijadas|vos listes|listes épinglées|deine listen|suas listas|リスト一覧|あなたのリスト|고정된 리스트|我的列表)$/u.test(s)) return 'mine';
    if (/^(?:discover(?: new| more)? lists|lists to follow|suggested lists|recommended lists|lists for you|lists you might like|descubre nuevas listas|おすすめのリスト)$/u.test(s)) return 'discover';
    if (/^(?:explore lists|you might like|who to follow|suggested for you|you might also like|more posts|discover more|relevant people|for you|following|home)$/u.test(s)) return 'other';
    return '';
  };
  const markers = [];
  for (const h of main.querySelectorAll(headings)) {
    if (h.closest(exclude + ',[role="link"],[role="button"]') || !h.getBoundingClientRect().height ||
        getComputedStyle(h).visibility !== 'visible' || getComputedStyle(h).opacity === '0') continue;
    const type = kind(h.innerText);
    // Offscreen headings can exclude adjacent recommendations, never supply them.
    if (type) markers.push({h,type:type === 'discover' && !visible(h) ? 'other' : type,region:h.closest(section)});
  }
  const regions = new Map();
  for (const region of main.querySelectorAll(scope)) {
    if (region.closest(exclude)) continue;
    const ref = document.getElementById(region.getAttribute('aria-labelledby') || '');
    const name = region.getAttribute('aria-label') ||
      (ref && main.contains(ref) && !ref.closest(exclude) && ref.innerText) || '';
    const type = kind(name);
    if (type && visible(region)) regions.set(region, type);
  }
  const feeds = all(main,'[role="feed"],[aria-label^="Timeline:" i]').filter(el =>
    visible(el) && !el.closest(exclude) && !regions.has(el) && el.querySelector(articleSelector));
  const active = feeds.filter(el => !feeds.some(other => el !== other && el.contains(other)));
  if (listFeed && active.length > 1) return null;
  const named = markers.some(m => m.type === 'mine') || [...regions.values()].includes('mine');
  return (el,purpose='row') => {
    if (listFeed && purpose === 'row' && active.length && !active[0].contains(el)) return false;
    let zone;
    for (let p = el.parentElement; p && p !== main; p = p.parentElement) {
      if (regions.get(p) === 'other') return false;
      if (regions.has(p) && !zone) zone = p;
    }
    let type = regions.get(zone);
    for (const {h,type:label,region} of markers) {
      if (zone && !zone.contains(h) || region && !region.contains(el)) continue;
      if (h.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING) type = label;
    }
    if (purpose === 'suggestion') return directory && type === 'discover';
    if (listFeed) return !type;
    if (purpose === 'signal' || listSearch) return !type || type === 'mine';
    // When X supplies explicit headings, don't mix unlabelled suggestions
    // into a signed-in directory. A plain directory still needs list cells.
    return type === 'mine' || !named && !type && !!el.closest(listCell + ',[role="list"],ul,ol');
  };
};
const inList = directory || listFeed || listSearch ? listScope() : null;
if ((directory || listFeed || listSearch) && !inList) return 'null';

const listCard = (a,suggestions=null) => {
  if (!listLink(a) || a.closest('button,[role="button"],' + articleSelector) ||
      !inList(a,suggestions ? 'suggestion' : 'row')) return;
  const cell = a.closest(listCell) || a;
  if (!visible(cell) || cell.querySelector(articleSelector) || sponsored(cell)) return;
  // A banner-only link can use the adjacent text in its own row, provided
  // every visible list link there identifies exactly the same destination.
  const links = all(cell,'a[href]').filter(link => visible(link) && link.pathname?.startsWith('/i/lists/'));
  if (links.some(link => !listLink(link) || link.pathname !== a.pathname)) return;
  const parts = lines(cell);
  const linked = lines(a)[0];
  if (!linked && !all(a,'img').some(visible)) return;
  const title = linked || parts[0];
  if (!title || title.length > 160 || /^@\w{1,15}$/.test(title)) return;
  const picture = all(cell,'img[src^="https://pbs.twimg.com/list_banner_img/"]').find(visible);
  const src = picture?.currentSrc || picture?.src || '';
  const preview = src.length <= 2048 &&
    /^https:\/\/pbs\.twimg\.com\/list_banner_img\/[1-9]\d{0,19}\/[\w.-]+(?:\?(?:name|format)=\w+(?:&(?:name|format)=\w+)*)?$/.test(src) ? src : null;
  const body = parts.filter(part => part !== title).join(' ').slice(0,700);
  const row = {kind:'List', title, body, preview, path:a.pathname};
  if (!suggestions) add(cell, row);
  else if (!suggestions.some(other => other.path === row.path)) suggestions.push(row);
};
