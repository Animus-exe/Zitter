const ignored = 'blockquote,button,[role="button"],[role="group"],time,svg,script,style,form,[role="tooltip"]';
const quote = el => el.matches('[data-testid="quoteTweet" i],[data-testid="quotedTweet" i],[data-testid="card.wrapper"]') ||
  el.matches('div[role="link"]') && !!el.querySelector('a[href*="/status/"]') &&
    !!el.querySelector('time[datetime],div[lang],[data-testid="tweetText"]');
const profile = /^\/(\w{1,15})\/?$/;
const local = a => a.origin === location.origin && !a.username && !a.password;
const person = a => {
  const name = a.pathname.match(profile)?.[1];
  return name && !reservedRoute.test(name) ? name : null;
};
const status = a => {
  const match = a.pathname.replace(/^\/i\/web\/status\//,'/i/status/')
    .match(/^\/(\w{1,15})\/status\/([1-9]\d{0,19})(?:\/(?:photo|video)\/[1-4])?\/?$/);
  return match && (match[1] === 'i' || !reservedRoute.test(match[1])) ? match : null;
};
// Keep the event phrase separate from the actor's display name, the post
// preview and controls. Display names alone never classify a notification.
const read = (root, skip, max, {summary = false, structural = false} = {}) => {
  const box = visibleBox(root);
  if (!box) return '';
  // A rounded scroll offset can expose just the card's padding. Keep the
  // full text of a clipped card only if some of that text is in view.
  let inView = structural || !box.clipped;
  let out = '';
  const walk = (el, depth) => {
    if (depth > 24 || out.length >= max * 3 || el === skip) return;
    if (el.nodeType === Node.TEXT_NODE) {
      const text = el.nodeValue.slice(0, max * 3);
      if (!inView && text.trim()) {
        const range = document.createRange();
        range.setStart(el,0);
        range.setEnd(el,text.length);
        inView = Array.from(range.getClientRects()).some(r =>
          r.width && r.height && r.left < box.right && r.right > box.left &&
          r.top < box.bottom && r.bottom > box.top);
      }
      out += text;
      return;
    }
    if (el.nodeType !== Node.ELEMENT_NODE ||
        el !== root && (el.matches(ignored) || el.matches(card) || quote(el)) ||
        summary && el.matches('a[href]') && !el.contains(skip) ||
        el.hidden || el.inert || el.getAttribute('aria-hidden') === 'true') return;
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.visibility !== 'visible' || style.opacity === '0') return;
    if (el.tagName === 'IMG') {
      const emoji = inlineEmoji(el);
      if (emoji) inView = true;
      out += emoji;
    }
    if (el.tagName === 'BR' || el.tagName === 'DIV') out += ' ';
    for (const child of el.childNodes) walk(child,depth+1);
    if (el.tagName === 'DIV') out += ' ';
  };
  walk(root,0);
  if (!inView) return '';
  return Array.from(out.replace(/\s+/g,' ').trim()).slice(0,max).join('');
};
const rows = [];
for (const shell of candidates) {
  if (!eligible(shell)) continue;
  // X can wrap one real post in a role=article layout container. Do not
  // promote an embedded post even when the reaction title is offscreen.
  let row = shell;
  if (shell.matches('div[role="article"],[data-testid="notification"]') &&
      shell.querySelector(card) && !read(shell,null,240,{structural:true})) {
    const nested = Array.from(shell.querySelectorAll(card)).filter(el =>
      visible(el) && !el.closest(outside + ',[data-testid="quoteTweet" i],[data-testid="quotedTweet" i]') &&
      el.parentElement.closest(card) === shell && !el.parentElement.closest('div[role="link"]'));
    if (nested.length !== 1) continue;
    row = nested[0];
  }
  const own = el => {
    if (!visible(el) || el.closest(outside)) return false;
    for (let p = el; p && p !== row; p = p.parentElement) {
      if (p.matches(card) || quote(p)) return false;
    }
    return true;
  };
  const find = selector => Array.from(row.querySelectorAll(selector)).find(own);
  const header = find('[data-testid="User-Name"]');
  const content = find('[data-testid="tweetText"]') ||
    Array.from(row.querySelectorAll('div[lang],span[lang]')).find(el =>
      own(el) && !header?.contains(el) && !el.closest('[data-testid="replyingTo"],button,[role="button"]') &&
      (!el.closest('a[href]') || status(el.closest('a[href]'))));
  const links = Array.from(row.querySelectorAll('a[href]')).filter(a =>
    own(a) && local(a) && !content?.contains(a) && !a.closest('button,[role="button"],[data-testid="replyingTo"]'));
  const people = new Map();
  const statuses = new Map();
  for (const a of links) {
    const name = person(a);
    if (name) people.set(name.toLowerCase(),name);
    const id = status(a);
    if (id) statuses.set(id[1].toLowerCase() + '/' + id[2],a);
  }
  const stamp = find('a[href] time[datetime]');
  const dated = stamp?.closest('a[href]');
  const permalink = statuses.size !== 1 ? null :
    links.includes(dated) && status(dated) ? dated : statuses.values().next().value;
  const postId = permalink && status(permalink);
  const single = people.size === 1 ? people.values().next().value : null;
  const who = postId && (postId[1] === 'i' ? single : people.get(postId[1].toLowerCase()));
  const byline = who && links.find(a => person(a)?.toLowerCase() === who.toLowerCase() &&
    (header ? header.contains(a) && read(header,null,240) : read(a,null,240)));
  const {unread,event} = indicators(shell,row,own,content);
  const post = !!(postId && byline && !permalink.contains(content) &&
    !['Like','Repost','Follow'].includes(event) && (row.matches('[data-testid="tweet"]') ||
     dated === permalink || header || content && !row.matches('[data-testid="notification"]')));
  const author = post && (header || byline);
  let title = read(author || row,content,240).replace(/\s*·\s*$/,'');
  let body = read(content,null,700);
  let summary = post ? '' : read(row,content,240,{summary:true});
  if (!title && !post && single) {
    const accessible = row.getAttribute('aria-label')?.trim();
    if (accessible && !/^(?:unread|read|new)(?: notification)?$/i.test(accessible))
      title = summary = Array.from(accessible).slice(0,240).join('');
    else if (event && event !== 'Other') title = '@' + single;
  }
  if (!title && !post && body) {
    title = Array.from(body).slice(0,240).join('');
    body = '';
  }
  if (!title && !body || !row.matches(card) && !postId && (!single || !summary && !event)) continue;
  const mismatchedByline = postId && !byline && !permalink.contains(content) &&
    (header || dated === permalink || row.matches('[data-testid="tweet"]')) &&
    !['Like','Repost'].includes(event);
  const actor = mismatchedByline ? null : post ? who : single;
  // Multiple names denote a group, so the first visible profile must not
  // receive attribution for everyone. A shared post can still be opened.
  const target = mismatchedByline ? null : postId ? '/' + (post ? who : postId[1]) + '/status/' + postId[2] :
    actor && !statuses.size ? '/' + actor : null;
  const marker = find('[data-testid="replyingTo"]');
  const replyLabel = post && normalized(read(marker || row,content,240));
  const addressed = replyLabel && Array.from(replyLabel.matchAll(/@(\w{1,15})\b/g), m => m[1]);
  const reply = !!(post && (marker || /(?:replying to|en respuesta a|en réponse à|antwort an|respondendo a|in risposta a|в ответ|返信先|답글|回复|回覆|ردًا على)\s*:?\s*@/u.test(replyLabel)) &&
    (!addressed.length || addressed.includes(handle.toLowerCase())));
  let avatar = null;
  if (actor) {
    const source = Array.from(row.querySelectorAll('img[src^="https://pbs.twimg.com/profile_images/"]')).find(img => {
      if (!own(img) || content?.contains(img)) return false;
      const a = img.closest('a[href]');
      if (a) return links.includes(a) && person(a)?.toLowerCase() === actor.toLowerCase();
      const box = img.closest('[data-testid^="UserAvatar-Container-"]');
      return box && box.dataset.testid.toLowerCase() === 'useravatar-container-' + actor.toLowerCase();
    });
    const url = source?.currentSrc || source?.src || '';
    if (/^https:\/\/pbs\.twimg\.com\/profile_images\/[1-9]\d{0,19}\/[\w.-]+(?:\?(?:name|format)=\w+(?:&(?:name|format)=\w+)*)?$/.test(url)
        && url.length <= 2048) avatar = url;
  }
  let time = (stamp || find('time[datetime]'))?.dateTime?.slice(0,40) || null;
  if (!time && post && postId[2].length >= 16) {
    const millis = Number(BigInt(postId[2]) >> 22n) + 1288834974657;
    if (millis <= Date.now() + 86400000) time = new Date(millis).toISOString();
  }
  rows.push({title,body,target,time,post,reply,actor,summary,event,unread,avatar});
  if (rows.length >= 32) break;
}
const empty = !rows.length && emptyColumn();
if (!rows.length && !empty || inColumn('[data-testid="error-detail"],[role="alert"]').length) return 'null';
return JSON.stringify({path,handle,empty,rows});
