// Optional recommendations from the same document as the signed-in Home
// articles. No navigation, expansion, scrolling or click targets from X.
const readHomeSidebar = () => {
  const all = (node, selector) => Array.from(node.querySelectorAll(selector));
  const scope = 'aside,[role="complementary"],section,[role="region"],div[aria-label^="Timeline:" i]';
  const explicit = '[data-testid="sidebarColumn"]';
  if (!document.querySelector(explicit + ',' + scope)) return;
  const ads = '[data-testid="placementTracking"],[data-testid="promotedTweet"],' +
    '[data-testid="AdBehaviorWrapper"],[data-promoted="true"]';
  const outside = ads + ',article,[role="article"],[role="feed"],blockquote,form,' +
    '[data-testid="primaryColumn"],[role="navigation"],nav,[role="listbox"],' +
    '[role="search"],[role="tooltip"],[contenteditable="true"]';
  // These caches live for this single synchronous observation. Multiple
  // labels in a row usually share the same chain of clipping ancestors.
  const styles = new WeakMap(), bounds = new WeakMap();
  const style = el => {
    if (!styles.has(el)) styles.set(el, getComputedStyle(el));
    return styles.get(el);
  };
  const rect = el => {
    if (!bounds.has(el)) bounds.set(el, el.getBoundingClientRect());
    return bounds.get(el);
  };
  const displayed = node => {
    if (!visible(node) || node.closest(outside)) return false;
    const box = rect(node);
    let l = Math.max(0, box.left), r = Math.min(innerWidth, box.right);
    let t = Math.max(0, box.top), b = Math.min(innerHeight, box.bottom);
    for (let el = node.parentElement; el; el = el.parentElement) {
      const s = style(el);
      if (s.opacity === '0' || s.visibility !== 'visible' || s.display === 'none') return false;
      if (s.overflowX === 'visible' && s.overflowY === 'visible') continue;
      const p = rect(el);
      if (s.overflowX !== 'visible') { l = Math.max(l, p.left); r = Math.min(r, p.right); }
      if (s.overflowY !== 'visible') { t = Math.max(t, p.top); b = Math.min(b, p.bottom); }
      if (l >= r || t >= b) return false;
    }
    return true;
  };
  const marked = all(document, explicit).filter(displayed);
  if (marked.length > 1) return;
  const rail = marked[0];
  // Other layouts use a labelled complementary landmark or region instead
  // of test IDs. Require the heading of the actual module for those rows.
  const headings = 'h1,h2,h3,[role="heading"]';
  const kind = str => {
    const s = (str || '').trim().replace(/^timeline:\s*/i, '').toLowerCase();
    if (/^(?:what['’]s happening|trending(?: now)?|trends for you|tendencias|tendances|trends|トレンド|트렌드|趋势|趨勢|المتداول)$/u.test(s)) return 'trends';
    if (/^(?:who to follow|you might like|suggested accounts|a quién seguir|vous aimerez peut-être|suggestions de comptes|wem folgen|おすすめユーザー|추천 사용자|推荐关注|推薦跟隨)$/u.test(s)) return 'people';
    return '';
  };
  const module = el => {
    const named = kind(el.getAttribute('aria-label'));
    if (named) return named;
    const titles = all(el, headings).filter(h => h.closest(scope) === el && kind(h.textContent) && displayed(h));
    return titles.length === 1 ? kind(label(titles[0])) : '';
  };
  const local = a => a.origin === location.origin && !a.username && !a.password && !a.hash;
  const ad = /^(?:ad|sponsored|promoted|promoted by .+|anuncio|publicité|anzeige|広告|광고|广告|إعلان)$/iu;
  // Only text from painted labels. Skip menu buttons, follow controls,
  // hidden descendants and icons other than verified inline emoji.
  const lines = root => {
    let text = '';
    const visit = (el,depth) => {
      if (text.length > 512 || depth > 18) return;
      if (el.nodeType === Node.TEXT_NODE) {
        text += el.nodeValue.slice(0,513).replace(/\s+/g,' ');
        return;
      }
      if (el.nodeType !== Node.ELEMENT_NODE || el.matches('script,style,svg,input,textarea') ||
          el !== root && (el.matches('button,[role="button"]') || !displayed(el))) return;
      const block = el.matches('div,p,a,li,br') && !style(el).display.startsWith('inline');
      if (block) text += '\n';
      if (el.tagName === 'IMG') text += inlineEmoji(el);
      for (const child of el.childNodes) visit(child,depth+1);
      if (block || el.tagName === 'BR') text += '\n';
    };
    visit(root,0);
    return text.length > 512 ? [] : text.split('\n').map(s => s.trim()).filter(Boolean);
  };
  const trends = [], suggestions = [];
  const count = /^\d[\d.,\s]*[KMB]?\s*(?:posts?|tweets?|publicaciones|ポスト|게시물)$/iu;
  const topic = (row, links, parts) => {
    if (trends.length >= 6 || links.length > 1 || parts.some(s => s.startsWith('@'))) return;
    const a = links[0];
    const queries = a && new URL(a.href).searchParams.getAll('q');
    if (a && (a.pathname !== '/search' || queries.length !== 1)) return;
    const posts = parts.find(s => count.test(s));
    const rest = parts.filter(s => s !== posts);
    if (!rest.length || rest.length > 2) return;
    const category = rest.length === 2 ? rest.shift() : null;
    const title = rest[0];
    if (category && !/trend|tendencia|tendance|[·•]|トレンド|트렌드|趋势|趨勢/iu.test(category)) return;
    if (!a && !category && !posts && !row.matches('[data-testid="trend"]')) return;
    if (a && title.toLowerCase() !== queries[0].toLowerCase()) return;
    if (title.length > 100 || trends.some(t => t.title.toLowerCase() === title.toLowerCase())) return;
    trends.push({title, category, posts});
  };
  const person = (row, links, parts) => {
    if (suggestions.length >= 3 || !links.length) return;
    const who = links[0].pathname.match(/^\/(\w{1,15})\/?$/)?.[1];
    if (!who || reservedRoute.test(who)) return;
    const key = who.toLowerCase(), tag = '@' + key;
    if (key === handle.toLowerCase() || suggestions.some(p => p.handle.toLowerCase() === key) ||
        links.some(a => a.search || a.pathname.replace(/\/$/, '').toLowerCase() !== '/' + key)) return;
    const labels = links.flatMap(lines);
    if (![...labels,...parts].some(s => s.toLowerCase() === tag) ||
        [...labels,...parts].some(s => /^@\w{1,15}$/i.test(s) && s.toLowerCase() !== tag)) return;
    if (all(row,'button,[role="button"]').some(el => displayed(el) &&
        /^(?:following|unfollow|pending|requested)\b/i.test((el.getAttribute('aria-label') || el.innerText || '').trim()))) return;
    const name = labels.find(s => !s.startsWith('@')) ||
      (parts.length > 1 && !parts[0].startsWith('@') ? parts[0] : who);
    const verified = links.some(a => all(a,'[data-testid="icon-verified"],svg[aria-label="Verified account" i]').some(displayed));
    const img = links.map(a => a.querySelector('img[src*="/profile_images/"]')).find(Boolean);
    suggestions.push({handle:who, name, verified, avatar:image(img,'profile_images')});
  };
  const seen = new Set();
  const regions = rail ? [rail, ...all(rail,scope)] : all(document,scope);
  const trend = '[data-testid="trend"]', cell = '[data-testid="UserCell"]';
  let budget = 48;
  for (const area of regions.slice(0,24)) {
    if (!budget || trends.length >= 6 && suggestions.length >= 3) break;
    const type = module(area);
    if (type === 'trends' && trends.length >= 6 || type === 'people' && suggestions.length >= 3) continue;
    const selector = type === 'trends' ? trend + ',[role="link"],a[href*="/search?"]' :
      type === 'people' ? cell + ',[role="button"],[role="link"],[role="listitem"],li' :
      area === rail || area.matches('aside,[role="complementary"]') ? trend + ',' + cell : '';
    if (!selector || !area.querySelector(selector) || !displayed(area)) continue;
    if (budget === 48 && shown('dialog[open],[role="dialog"],[aria-modal="true"],[role="menu"]').length) return;
    for (const row of all(area,selector)) {
      if (!budget || trends.length >= 6 && suggestions.length >= 3) break;
      budget--;
      if (seen.has(row) || !displayed(row) || row.querySelector(outside + ',' + trend + ',' + cell)) continue;
      if (row.parentElement.closest(trend + ',' + cell) ||
          row.parentElement.closest('[role="link"]') && type === 'trends') continue;
      const isTrend = row.matches(trend) || type === 'trends' && !row.matches(cell);
      if (type && isTrend !== (type === 'trends')) continue;
      const links = (row.matches('a[href]') ? [row] : all(row,'a[href]')).filter(displayed);
      if (links.some(a => !local(a)) || !isTrend && !links.length) continue;
      seen.add(row);
      const parts = lines(row);
      if (!parts.length || parts.some(s => ad.test(s)) || ad.test(row.getAttribute('aria-label')) ||
          all(row,'[aria-label],span').some(el => ad.test((el.getAttribute('aria-label') || el.innerText || '').trim()) && displayed(el))) continue;
      if (isTrend) topic(row,links,parts);
      else person(row,links,parts);
    }
  }
  if (trends.length || suggestions.length) return {trends,suggestions};
};
// A layout change in an optional card must never prevent sign-in or Home.
const homeSidebar = () => {
  try { return readHomeSidebar(); } catch { return undefined; }
};
