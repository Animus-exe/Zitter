// Shared in the isolated Home, thread and search readers. X sometimes wraps
// a semantic <article> in a role=article layout container. A genuine nested
// post in an article with its own byline is a quote, never another result.
const articleSelector = 'article,[role="article"]';
const quoteSelector = 'blockquote,[data-testid="quoteTweet" i],[data-testid="quotedTweet" i],[data-testid="card.wrapper"]';
const topLevelPost = row => {
  if (row.parentElement.closest('article,aside,[role="complementary"],[data-testid="sidebarColumn"],' + quoteSelector)) return false;
  const outer = row.parentElement.closest('[role="article"]');
  if (!outer) return true;
  // X can render another permalink beside the inner article. Only a
  // distinct outer *byline* establishes a quote. A link alone does not.
  const parent = postByline(outer);
  if (!parent) return true;
  const inner = postByline(row);
  return !!inner?.status && inner.status[2] === parent.status?.[2];
};

const postByline = (row, route = null, displayName = a => (a.innerText || '').trim(), detail = null) => {
  const own = node => {
    if (node.closest(articleSelector + ',' + quoteSelector) !== row) return false;
    for (let el = node; el && el !== row; el = el.parentElement) {
      if (el.hidden || el.inert || el.getAttribute('aria-hidden') === 'true') return false;
      if (!el.matches('a[href]') && el.getAttribute('role') === 'link' &&
          el.querySelector('[data-testid="User-Name"],[data-testid="tweetText"],div[lang],time[datetime]')) return false;
    }
    return true;
  };
  const find = selector => Array.from(row.querySelectorAll(selector)).find(own);
  const test = key => find('[data-testid="' + key + '"]');
  const header = test('User-Name');
  const body = selector => Array.from(row.querySelectorAll(selector)).find(el =>
    own(el) && !row.contains(el.closest('a[href],button,[role="button"]')));
  const content = test('tweetText') || body('div[lang]') || body('span[lang]');
  const inText = a => {
    const block = a.closest('div[lang],[data-testid="tweetText"]');
    return content?.contains(a) || block !== row && row.contains(block);
  };
  const normalized = a => a && a.origin === location.origin && !a.username && !a.password
    ? a.pathname.replace(/^\/i\/web\/status\//, '/i/status/').replace(/\/$/, '') : '';
  const profile = /^\/([a-z0-9_]{1,15})(?:\/status\/([1-9]\d{0,19}))?$/i;
  const eligible = el => own(el) && !inText(el) && !el.closest('[data-testid="replyingTo"]');
  const time = Array.from(row.querySelectorAll('time[datetime]')).find(eligible);
  // The relative time is often just a span. Prefer the byline permalink,
  // then the post's own analytics control. Never use a link in its text.
  const statusAnchor = root => root && Array.from(root.querySelectorAll('a[href*="/status/"]'))
    .find(a => eligible(a) && !!normalized(a).match(profile)?.[2]);
  const permalink = time?.closest('a[href]') || statusAnchor(header) || statusAnchor(row) ||
    Array.from(row.querySelectorAll('[role="group"] a[href*="/analytics"]')).find(a =>
      eligible(a) && normalized(a).endsWith('/analytics') &&
      !!normalized(a).slice(0, -10).match(profile)?.[2]);
  // Only the conversation reader can supply additional footer evidence.
  // Action controls never inherit an identity from a plain-text dateline.
  const extra = !permalink && detail && detail(row, {content, test, find, eligible, normalized, time});
  if (extra?.conflict) return null;
  const link = permalink || extra?.link;
  const status = (extra?.path || normalized(link).replace(/\/analytics$/, '')).match(profile);
  if (link ? !status?.[2] : !time && !extra?.expanded || !route?.[2] || route[1] === 'i') return null;
  let created = time?.dateTime;
  if (!created) {
    const id = status?.[2] || (extra?.expanded && route?.[2]);
    if (!id || id.length < 16) return null;
    // Preserve the entire Snowflake ID before removing the 22 low bits.
    const millis = Number(BigInt(id) >> 22n) + 1288834974657;
    if (millis > Date.now() + 86400000) return null;
    created = new Date(millis).toISOString();
  }
  const author = (status || route)[1].toLowerCase();
  const profiles = Array.from(row.querySelectorAll('a[href]')).filter(a => {
    if (!eligible(a)) return false;
    const target = normalized(a).match(profile);
    if (!target || target[2] || reservedRoute.test(target[1])) return false;
    if (author !== 'i') return target[1].toLowerCase() === author;
    return header ? header.contains(a) : !!(a.compareDocumentPosition(link) & Node.DOCUMENT_POSITION_FOLLOWING);
  });
  if (!profiles.length) return null;
  // A generic /i/status link does not identify the author. Don't guess when
  // a repost attribution and an author both appear ahead of the timestamp.
  const handle = normalized(profiles[0]).slice(1);
  if (author === 'i' && profiles.some(a => normalized(a).slice(1).toLowerCase() !== handle.toLowerCase())) return null;
  const by = profiles.find(a => displayName(a)) || profiles[0];
  return {own, find, test, header, content, time, link, status, created, by, handle,
    expanded:!!extra?.expanded};
};

// Detail pages sometimes have no permalink. Only the post with its own
// timestamp below the body or media can inherit the exact route identity.
// Replies use a byline clock and quotes and embedded controls are excluded.
const standalonePost = (row, meta) => {
  if (meta.link || !meta.time || meta.header?.contains(meta.time) || row.tabIndex === 0) return false;
  const body = meta.content || meta.test('tweetPhoto') ||
    meta.find('img[src^="https://pbs.twimg.com/media/"]') ||
    meta.find('[data-testid="videoPlayer"],[data-testid="videoComponent"],video');
  return !!body && !!(body.compareDocumentPosition(meta.time) & Node.DOCUMENT_POSITION_FOLLOWING);
};
