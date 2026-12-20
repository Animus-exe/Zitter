// A quote is a distinct card with its own byline. Only a real status link
// outside the body can identify it. Never infer a quote from ordinary prose.
const quotedPost = (row, original) => {
  const selector = 'blockquote,[data-testid="quoteTweet" i],[data-testid="quotedTweet" i],[role="link"]:not(a),article,[role="article"]';
  const candidates = new Map();
  for (const card of row.querySelectorAll(selector)) {
    if (!visible(card) || card.closest('[hidden],[inert],[aria-hidden="true"]') ||
        card.closest('[data-testid="tweetText"]') || card.closest('a[href]')) continue;
    // A layout wrapper around the original article is not a quoted post.
    if (card.contains(original.by) || card.contains(original.link)) continue;
    const byline = card.querySelector('[data-testid="User-Name"]');
    const text = card.querySelector('[data-testid="tweetText"]') ||
      Array.from(card.querySelectorAll('div[lang],span[lang]')).find(node =>
        !node.closest('a[href],button,[role="button"]') && !byline?.contains(node));
    const anchors = Array.from(card.querySelectorAll('a[href]')).filter(a =>
      visible(a) && a.origin === location.origin && !a.username && !a.password &&
      !text?.contains(a) && !a.closest('[data-testid="tweetText"]'));
    const targets = anchors.map(a => a.pathname.match(/^\/([a-z0-9_]{1,15})\/status\/([1-9]\d{0,19})\/?$/i))
      .filter(m => m && !reservedRoute.test(m[1]));
    if (!targets.length || targets.some(m => m[2] !== targets[0][2] ||
        m[1].toLowerCase() !== targets[0][1].toLowerCase())) continue;
    const [, handle, id] = targets[0];
    if (id === (original.status || route)?.[2]) continue;
    const by = anchors.find(a => a.pathname.toLowerCase() === '/' + handle.toLowerCase() &&
      label(a) && (!byline || byline.contains(a)));
    if (!by) continue;
    const photo = image(card.querySelector('img[src^="https://pbs.twimg.com/media/"]'),'media');
    const excerpt = visible(text) ? body(text) : '';
    if (!photo && !excerpt) continue;
    candidates.set(id,{id, text:excerpt, photo, author:{
      id:'',handle,name:name(by,handle),verified:verified(byline),
      avatar:bylinePortrait(card, handle, el => card.contains(el) && !text?.contains(el))
    }});
  }
  return candidates.size === 1 ? candidates.values().next().value : null;
};
