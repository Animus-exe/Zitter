// One rendered website card per post. Never resolve a short URL or derive
// one from the title, an image, a nearby text link or an accessibility label.
const readLinkCard = (row, meta) => {
  const anchors = row.querySelectorAll('a[href^="https://"]');
  if (!anchors.length || anchors.length > 64 || !meta?.by) return;
  const ad = '[data-testid="placementTracking"],[data-testid="promotedTweet"],[data-testid="adContainer"],' +
    '[data-testid="AdBehaviorWrapper"],[data-testid="promotedIndicator"],[data-promoted="true"],' +
    '[aria-label="Ad" i],[aria-label="Promoted" i],[aria-label="Advertisement" i],[aria-label="Sponsored" i]';
  if (row.closest(ad) || row.querySelector(ad)) return;
  const excluded = 'aside,nav,form,button,[role="button"],[role="menu"],[role="complementary"],' +
    '[data-testid="sidebarColumn"],[data-testid="tweetText"],[data-testid="User-Name"],[data-testid="replyingTo"],' +
    'blockquote,[data-testid="quoteTweet" i],[data-testid="quotedTweet" i],[contenteditable],div[lang],span[lang],' +
    '[role="link"]:not(a),[hidden],[inert],[aria-hidden="true"]';
  const marker = '[data-testid="card.wrapper"],[data-testid^="card.layout"]';
  const controls = articleSelector + ',[data-testid="tweetText"],[data-testid="User-Name"],blockquote,' +
    '[data-testid="quoteTweet" i],[data-testid="quotedTweet" i],time,aside,nav,form,input,textarea,select,' +
    'video,iframe,[contenteditable],button,[role="button"],[role="link"]:not(a),[role="menu"]';
  // Check ancestor opacity and clipping once per branch. A visible layout
  // rectangle alone is insufficient for cropped or fading-out cards.
  const clips = new Map();
  const clipBounds = (el, depth = 0) => {
    if (!el) return {left:0, top:0, right:innerWidth, bottom:innerHeight};
    if (depth > 64) return;
    if (clips.has(el)) return clips.get(el);
    const bounds = clipBounds(el.parentElement, depth + 1);
    const style = getComputedStyle(el);
    if (!bounds || style.opacity === '0' || style.visibility !== 'visible' || style.display === 'none') return;
    if (style.overflowX === 'visible' && style.overflowY === 'visible') {
      clips.set(el, bounds);
      return bounds;
    }
    const {left, right, top, bottom} = el.getBoundingClientRect();
    const clip = {...bounds};
    if (style.overflowX !== 'visible') {
      clip.left = Math.max(left, clip.left);
      clip.right = Math.min(right, clip.right);
    }
    if (style.overflowY !== 'visible') {
      clip.top = Math.max(top, clip.top);
      clip.bottom = Math.min(bottom, clip.bottom);
    }
    clips.set(el, clip);
    return clip;
  };
  const exposed = el => {
    const clip = clipBounds(el.parentElement);
    if (!clip || clip.left >= clip.right || clip.top >= clip.bottom) return false;
    const r = el.getBoundingClientRect();
    return r.left < clip.right && r.right > clip.left && r.top < clip.bottom && r.bottom > clip.top;
  };
  const roots = new Set();
  let url, domain, marked = false;
  for (const a of anchors) {
    if (a.closest(articleSelector) !== row || a.closest(excluded) ||
        meta.content?.contains(a) || meta.header?.contains(a) ||
        !(meta.by.compareDocumentPosition(a) & Node.DOCUMENT_POSITION_FOLLOWING) ||
        !visible(a) || /(^|\.)(x|twitter)\.com$/i.test(a.hostname) || !exposed(a)) continue;
    const wrapper = a.closest('[data-testid="card.wrapper"]') || a.closest(marker);
    const root = wrapper || a;
    if (root.contains(meta.by) || root.contains(meta.content) || root.querySelector(controls) ||
        root.querySelector('a a') || !visible(root)) return;
    const href = a.getAttribute('href');
    if (href.length > 2048 || !/^https:\/\/[a-z0-9.-]+(?:[/?#][^\s\\]*)?$/i.test(href) ||
        !a.hostname || /[=&]/.test(a.hash) ||
        Array.from(new URLSearchParams(a.search).keys()).some(key =>
          /(?:token|password|secret|signature|session|auth|credential|^(?:api[_-]?key|key|sig|code))$/i.test(key)) ||
        (url && url !== href)) return;
    url = href;
    domain = a.hostname;
    marked ||= !!wrapper;
    roots.add(root);
    if (roots.size > 2) return;
  }
  if (!url) return;
  // The large-card layout can split artwork and "From ..." between two
  // anchors. Both must be visible and point to exactly the same URL.
  if (roots.size > 1 && Array.from(roots).some(root => !root.matches('a'))) return;
  const badges = row.querySelectorAll('span,div[dir="auto"]');
  if (badges.length > 256) return;
  for (const el of badges) {
    if (el.childElementCount || el.closest('a,' + excluded) || el.closest(articleSelector) !== row ||
        meta.content?.contains(el) || !visible(el)) continue;
    if (/^(?:ad|advertisement|promoted|sponsored|anuncio|publicité|anzeige|広告|광고|广告|إعلان)$/iu.test(el.textContent.trim())) return;
  }

  let visited = 0, text = '', artwork;
  const visit = (el, depth) => {
    if (++visited > 96 || depth > 16 || text.length > 1024) return false;
    if (el.nodeType === Node.TEXT_NODE) {
      if (el.length > 1024) return false;
      text += el.nodeValue;
      return true;
    }
    if (el.nodeType !== Node.ELEMENT_NODE || el.matches('svg,script,style')) return true;
    if (el.matches('a') && (el.getAttribute('href') !== url || !visible(el))) return false;
    if (el.tagName === 'IMG') {
      const raw = el.getAttribute('src') || '';
      const dir = raw.length <= 2048 && raw.match(/^https:\/\/pbs\.twimg\.com\/(card_img|card|semantic_core_img)\/[a-z0-9_/-]+(?:\.(?:jpg|jpeg|png|webp))?(?:\?(?:format|name)=[a-z0-9]+(?:&(?:format|name)=[a-z0-9]+)?)?$/i)?.[1];
      const src = dir && exposed(el) && image(el, dir) === raw && raw;
      if (src && artwork && src !== artwork) return false;
      if (src) artwork = src;
      else if (!dir) text += inlineEmoji(el);
      return true;
    }
    if (el.matches('br')) { text += '\n'; return true; }
    if (!visible(el) || !exposed(el)) return true;
    const block = el.matches('div,p,li,h1,h2,h3,[role="heading"]');
    if (block) text += '\n';
    for (const child of el.childNodes) if (!visit(child, depth+1)) return false;
    if (block) text += '\n';
    return true;
  };
  let title, displayed_domain;
  for (const root of roots) {
    text = '';
    if (!visit(root, 0) || text.length > 1024) return;
    let headline;
    for (const line of text.split('\n')) {
      const value = line.replace(/\s+/g,' ').trim();
      if (!value) continue;
      const site = value.match(/^(?:from\s+)?((?:[a-z0-9-]+\.)+[a-z]{2,63})$/i)?.[1].toLowerCase();
      if (site) {
        if (displayed_domain && displayed_domain !== site) return;
        displayed_domain = site;
      } else headline ||= value;
    }
    if (title && headline && title !== headline) return;
    title ||= headline;
  }
  if (!title || title.length > 512 || (!marked && !artwork && !displayed_domain)) return;
  return {title, domain, displayed_domain, url, image:artwork};
};
