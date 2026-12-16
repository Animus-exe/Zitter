const local = a => a && a.origin === location.origin && !a.username && !a.password;
const img = el => {
  if (!visible(el)) return null;
  const src = el.poster || el.currentSrc || el.src || '';
  if (src.length > 2048 || !src.startsWith('https://pbs.twimg.com/')) return null;
  const url = new URL(src);
  if (url.hash || !/^\/(?:profile_images|media|ext_tw_video_thumb|tweet_video_thumb|amplify_video_thumb)\/./.test(url.pathname)) return null;
  for (const key of url.searchParams.keys()) if (key !== 'name' && key !== 'format') return null;
  return src;
};
const profile = /^\/([a-z0-9_]{1,15})$/i;
const status = /^\/([a-z0-9_]{1,15})\/status\/([1-9]\d{0,19})(?:\/(?:photo|video)\/\d+)?$/i;
const filter = wanted.searchParams.get('f');
const people = path === '/i/connect_people' || filter === 'user';
const explore = path.startsWith('/explore');
const rows = [], nodes = [];
const seen = new Set();
const add = (node, row) => {
  const key = row.kind + ':' + (row.path?.toLowerCase() || row.title);
  if (!row.title || seen.has(key)) return;
  seen.add(key);
  nodes.push(node);
  rows.push(row);
};
const avatar = 'img[src^="https://pbs.twimg.com/profile_images/"]';
const thumbnail = 'img[src^="https://pbs.twimg.com/media/"],video[poster]';
const post = tile => {
  if (!topLevelPost(tile)) return;
  const meta = postByline(tile,null,label);
  if (!meta || !visible(meta.by) || !visible(meta.link)) return;
  const {find, content, status, handle, by, created} = meta;
  const body = label(content, 700);
  const preview = img(find(thumbnail));
  if (!body && !preview || filter === 'media' && !preview) return;
  add(tile,{kind:'Post', title:label(by).split('\n')[0] || handle, path:'/' + handle + '/status/' + status[2],
    body, preview, avatar:img(find(avatar)), time:created});
};
const lines = el => label(el, 1000).split(/\n+/).map(s => s.trim()).filter(Boolean);
const trend = node => {
  if (node.closest('[data-testid="UserCell"]') || node.parentElement.closest('[data-testid="trend"]')) return;
  const a = node.matches('a') ? node : node.querySelector('a[href^="/search?"]');
  const q = visible(a) && local(a) && a.pathname === '/search' && new URL(a.href).searchParams.get('q');
  const parts = lines(node);
  if (parts.some(s => /^@[a-z0-9_]{1,15}$/i.test(s))) return;
  const context = s => /trending|tendencia|tendance|\d[\d.,]*[KMB]?\s+posts?\b|^\d+\s*·/i.test(s);
  if (!q && !node.matches('[data-testid="trend"]') &&
      !parts.some(s => context(s) || s.startsWith('#'))) return;
  const title = parts.find(s => q && s.toLowerCase() === q.toLowerCase()) ||
    parts.find(s => !context(s) && !/^\d+$/.test(s));
  if (title && title.length <= 160) {
    add(node,{kind:'Trend', title, body:parts.filter(s => s !== title).slice(0,2).join(' · ').slice(0, 400)});
  }
};
const person = (a, name) => {
  const box = a.closest('[data-testid="UserCell"],[role="button"],div[role="link"],[role="listitem"]') || a.parentElement;
  if (!visible(box) || box === main) return;
  const parts = lines(box);
  const tag = '@' + name;
  if (!parts.some(s => s.toLowerCase() === tag.toLowerCase())) return;
  const info = parts.filter(s => s.toLowerCase() !== tag.toLowerCase() && !/^(?:follow|following|follows you|unfollow)$/i.test(s));
  const title = info.shift() || tag;
  add(a,{kind:'Person', title:title.slice(0, 160), body:info.join(' ').slice(0, 700),
    path:a.pathname, avatar:img(box.querySelector(avatar))});
};
const candidates = listFeed ? articleSelector : directory || filter === 'list' ? 'a[href*="/i/lists/"]' :
  articleSelector + ',a[href],div[role="link"],[data-testid="trend"]';
for (const node of main.querySelectorAll(candidates)) {
  if (rows.length >= 32) break;
  if (directory || filter === 'list') {
    if (visible(node)) listCard(node);
    continue;
  }
  if (node.matches(articleSelector)) {
    if (!people && visible(node) && (!listFeed || inList(node) && !sponsored(node))) post(node);
    continue;
  }
  if (filter === 'live' || node.closest(articleSelector) || !visible(node)) continue;
  const anchor = node.matches('a[href]');
  if (anchor && !local(node)) continue;
  if (explore && (anchor ? node.pathname === '/search' : !node.querySelector('article,[role="article"]'))) {
    trend(node);
  }
  if (!anchor) continue;
  const user = node.pathname.match(profile);
  if (user && !reservedRoute.test(user[1]) && (people || !filter)) person(node,user[1]);
  if (filter === 'media') {
    const match = node.pathname.match(status);
    const preview = img(node.querySelector(thumbnail));
    if (match && preview && !reservedRoute.test(match[1]))
      add(node,{kind:'Post', path:'/' + match[1] + '/status/' + match[2], title:match[1], body:'', preview});
  }
}

const signal = selector => all(main,selector).filter(el => visible(el) &&
  !el.closest(articleSelector + ',a[href],[data-testid="trend"],[data-testid="UserCell"]') &&
  (!inList || inList(el,'signal')));
const failed = signal('[role="alert"],[data-testid="error-detail"],[data-testid="errorMessage"]').length > 0;
const loading = !!main.closest('[aria-busy="true"]') ||
  signal('[role="progressbar"],[aria-busy="true"],progress').length > 0 ||
  signal('[role="status"]').some(el =>
    /^loading(?:\s*(?:…|\.{1,3}))?$/i.test((el.getAttribute('aria-label') || label(el)).trim()));
const empty = !rows.length && (signal('[data-testid="emptyState"],[data-testid="empty_state_header_text"]').length > 0 ||
  (directory || listFeed) && signal('[role="heading"],h1,h2,h3,span,p').some(el =>
    (directory ? /^(?:no lists(?: found| yet)?|you (?:don['’]t have|haven['’]t (?:created(?: or followed)?|followed)) any lists(?: yet)?)(?:\.|$)/i :
      /^(?:no posts(?: found| yet)?|this list (?:is empty|has no posts)(?: yet)?)\.?$/i).test(label(el))) ||
  signal('[role="heading"],h1,h2,span').some(el => /^no (?:results|people|posts|lists) (?:found|for)\b/i.test(label(el))));
