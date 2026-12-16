// One bounded continuation in the isolated WKContentWorld. It is replaced
// on every sample, including a failed ownership or route check. Retain only
// bounded ID/handle references for reply matching, never text, media or
// credentials. Weak keys cannot retain DOM nodes between samples.
const threadSlot = Symbol.for('dev.zitter.thread-reader');
const previousThread = globalThis[threadSlot];
if (previousThread) delete globalThis[threadSlot];

// Used by the separate page-down gesture. This method reads only its
// receiver and argument, never the snapshot's lexical variables or caches.
function verifyThreadRow(row) {
  const pin = this.proofs.get(row);
  if (!pin || !row.isConnected || location.pathname !== this.path ||
      row.dataset.statusId !== pin.status || row.dataset.tweetId !== pin.tweet) return false;
  // Check every wrapper up to the original column. A reused list may
  // acquire a different label or group without replacing any articles.
  for (let p = row; ; p = p.parentElement) {
    const tag = this.wrappers.get(p);
    if (!tag || p.getAttribute('role') !== tag.role ||
        p.dataset.conversationId !== tag.group ||
        p.getAttribute('data-testid') !== tag.test ||
        p.getAttribute('aria-labelledby') !== tag.ref ||
        tag.name !== undefined && p.getAttribute('aria-label') !== tag.name) return false;
    if (tag.heading) {
      const heading = tag.heading.deref();
      if (!heading || document.getElementById(tag.ref) !== heading ||
          heading.getAttribute('role') !== tag.headingRole || heading.innerText !== tag.title ||
          heading.closest('article,[role="article"],aside,nav,form,blockquote,[role="complementary"]')) return false;
    }
    if (this.column.has(p)) break;
    if (!p.parentElement || tag.parent?.deref() !== p.parentElement) return false;
  }
  // The original byline and permalink must still identify this article.
  // Do not keep query strings, article text, or strong references to nodes.
  for (const proof of pin.links) {
    const a = proof.node.deref();
    if (!a || !row.contains(a) || a.parentElement !== proof.parent.deref() ||
        !a.hasAttribute('href') || a.origin !== location.origin || a.username || a.password ||
        a.pathname !== proof.path || a.closest('article,[role="article"]') !== row ||
        a.closest('blockquote,[data-testid="quoteTweet" i],[data-testid="quotedTweet" i]')) return false;
  }
  if (pin.detail && !row.contains(pin.detail.deref() || null)) return false;
  return true;
}

const threadDigits = value => value.replace(/[٠-٩۰-۹０-９]/gu, c => String(c.codePointAt(0) & 15));
const threadLabel = s => (s || '').normalize('NFKC').toLowerCase()
  .replace(/[\u061c\u200e\u200f\u2066-\u2069]/gu,'').trim().replace(/\s+/gu,' ');
// Match complete accessibility names, not words in a title or author name.
const threadKind = raw => {
  const text = threadLabel(raw);
  const title = text.replace(/^(?:timeline|cronología|cronologia|fil|fil d['’]actualité|zeitachse|tijdlijn|linha do tempo|zaman akışı|oś czasu|лента|タイムライン|타임라인|时间线|時間軸|الخط الزمني|टाइमलाइन)\s*:\s*/u,'');
  if (/^(?:replies|post replies|respuestas|réponses|antworten|risposte|respostas|reacties|yanıtlar|odpowiedzi|ответы|返信|답글|回复|回覆|الردود|जवाब)$/u.test(title)) return 'replies';
  if (/^(?:conversation|post|thread|conversación|publicación|conversa|publicação|conversazione|unterhaltung|konversation|beitrag|gesprek|bericht|sohbet|gönderi|rozmowa|ветка|обсуждение|会話|ポスト|スレッド|대화|게시물|对话|帖子|對話|貼文|محادثة|المحادثة|منشور|بातचीत|पोस्ट)$/u.test(title)) return 'thread';
  return title !== text ? 'other' : '';
};

// A selected post can have its date below the text or media, outside any
// link. Only the named status route may supply an ID in that layout.
const threadDetail = (row, {content, test, find, eligible, normalized, time}) => {
  const analytics = Array.from(row.querySelectorAll('a[href*="/analytics"]')).find(a =>
    eligible(a) && /^\/\w{1,15}\/status\/[1-9]\d{0,19}\/analytics$/.test(normalized(a)));
  if (analytics) return {link:analytics};
  // A media-only row may expose the ID only on its own photo or video.
  // Never infer it from an ordinary link in a caption or from a quote.
  const media = new Map();
  for (const link of row.querySelectorAll('a[href*="/status/"]')) {
    if (!eligible(link) || !visible(link) ||
        !link.querySelector('img[src^="https://pbs.twimg.com/media/"],video[poster]')) continue;
    const path = normalized(link).match(/^(\/\w{1,15}\/status\/[1-9]\d{0,19})\/(?:photo|video)\/[1-4]$/);
    if (path) media.set(path[1],link);
  }
  if (media.size > 1) return {conflict:true};
  for (const [path,link] of media) return {path,link};
  if (route[1] === 'i') return null;
  const body = content || test('tweetPhoto') || find('img[src^="https://pbs.twimg.com/media/"],' +
    '[data-testid="videoPlayer"],[data-testid="videoComponent"],video,img[src*="_video_thumb/"]');
  if (!body) return null;
  const after = el => !!(body.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING);
  if (time && after(time)) return {expanded:true};
  if (row.dataset.tweetId === route[2] || row.dataset.statusId === route[2]) return {expanded:true};
  // A plain dateline is distinct from a reply's relative byline timestamp.
  // Never use the text of the post, quoted card or a date in the byline.
  for (const el of row.querySelectorAll('span,div,time,footer')) {
    if (!eligible(el) || !after(el) || !visible(el) || el.closest('a,button,[role="button"]') ||
        el.querySelector(articleSelector + ',' + quoteSelector + ',a,button,[role="button"]')) continue;
    const stamp = threadDigits(threadLabel(el.innerText));
    if (stamp.length <= 96 && /(?:^|\D)\d{1,2}:\d\d(?!\d)/.test(stamp) && /(?:^|\D)20\d{2}(?!\d)/.test(stamp))
      return {expanded:true};
  }
  return null;
};

// Only accept the selected conversation. A second timeline below the
// post can contain ordinary, unrelated articles with valid bylines.
const readThread = () => {
  const [,target,id] = route;
  const outside = 'aside,nav,form,blockquote,[role="complementary"],[role="navigation"],' +
    '[data-testid="sidebarColumn"],[data-testid="placementTracking"],[data-testid="AdBehaviorWrapper"],' +
    '[data-testid="promotedTweet"],[data-testid="adContainer"],[data-promoted="true"],[data-testid="UserCell"],[aria-label="Advertisement" i]';
  const rendered = (el, clipped = true) => {
    if (el.closest(outside + ',[hidden],[inert],[aria-hidden="true"]')) return false;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return false;
    let top = Math.max(0,r.top), bottom = Math.min(innerHeight,r.bottom);
    let left = Math.max(0,r.left), right = Math.min(innerWidth,r.right);
    for (let p = el; p; p = p.parentElement) {
      const css = getComputedStyle(p);
      if (css.display === 'none' || css.visibility !== 'visible' || css.opacity === '0') return false;
      if (!clipped || el === p || css.overflowY === 'visible' && css.overflowX === 'visible') continue;
      const b = p.getBoundingClientRect();
      if (css.overflowY !== 'visible') {top = Math.max(top,b.top); bottom = Math.min(bottom,b.bottom);}
      if (css.overflowX !== 'visible') {left = Math.max(left,b.left); right = Math.min(right,b.right);}
    }
    return !clipped || top < bottom && left < right;
  };
  const before = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
  // Some layouts use a roleless named wrapper. Others label a feed or
  // section by referencing an external heading in the same primary column.
  const kinds = new Map();
  const kind = el => {
    if (!el || !el.matches('main,section,div,[role="region"],[role="feed"],[role="main"]') ||
        el.matches('[role="button"],[role="link"]')) return '';
    if (kinds.has(el)) return kinds.get(el);
    let title = el.getAttribute('aria-label');
    const heading = el.getAttribute('aria-labelledby');
    if (!title && heading) {
      const ref = document.getElementById(heading);
      if (ref && column.contains(ref) && !ref.closest(articleSelector + ',' + outside) &&
          ref.matches('h1,h2,h3,[role="heading"]')) title = ref.innerText;
    }
    // An exact conversation ID can identify an otherwise untranslated feed.
    // An unnamed feed often sits inside the actual named list. Do not let
    // that layout-only wrapper hide the verified conversation above it.
    const value = threadKind(title) || (el.dataset.conversationId === id ? 'identified' : '') ||
      ((title || heading) && el.matches('[role="region"],[role="feed"],section') ? 'other' : '');
    kinds.set(el,value);
    return value;
  };
  let overlayList = null;
  const region = el => {
    for (let p = el; p && column.contains(p); p = p.parentElement) {
      if (!p.matches(articleSelector) && kind(p)) return p;
    }
    return overlayList?.contains(el) ? overlayList : null;
  };
  const recognized = el => !!el && (el === overlayList || ['thread','replies','identified'].includes(kind(el)));
  const adLabel = /^(?:ad|advertisement|promoted|sponsored|anuncio|promocionado|publicité|sponsorisée?|anzeige|gesponsert|werbung|anúncio|patrocinado|promovido|pubblicità|sponsorizzato|advertentie|gesponsord|reklam|sponsorlu|реклама|広告|プロモーション|광고|广告|廣告|推广|推廣|إعلان|विज्ञापन)$/u;
  const explicitId = el => el.closest('[data-conversation-id]')?.dataset.conversationId;
  const candidates = [];
  const displayed = [];
  for (const row of column.querySelectorAll(articleSelector)) {
    if (!rendered(row) || !topLevelPost(row)) continue;
    displayed.push(row);
    const meta = postByline(row, route, label, threadDetail);
    if (!meta) continue;
    const key = meta.status?.[2] || id;
    if ([row.dataset.tweetId,row.dataset.statusId].some(v => v && v !== key)) continue;
    if (!meta.link && !(meta.expanded || standalonePost(row,meta))) continue;
    if (key === id && target !== 'i' && meta.handle.toLowerCase() !== target.toLowerCase()) return null;
    const ad = meta.test('promotedIndicator') || meta.test('placementTracking') ||
      Array.from(row.querySelectorAll('span,[aria-label],div[dir="auto"]')).some(el =>
        !meta.content?.contains(el) && !el.closest('a,button,[role="button"]') && meta.own(el) &&
        adLabel.test(threadLabel(el.getAttribute('aria-label') || el.innerText)) && visible(el));
    if (ad) continue;
    // Some builds repeat a byline on the outer layout wrapper.
    const wrapper = candidates.at(-1);
    if (wrapper?.key === key && wrapper.row.contains(row) &&
        wrapper.meta.handle.toLowerCase() === meta.handle.toLowerCase()) candidates.pop();
    candidates.push({row, meta, key});
  }
  const focal = candidates.filter(c => c.key === id);
  if (focal.length > 1) return null;
  const focus = focal[0]?.row;
  const owner = account.handle.toLowerCase() + ':' + account.id;
  let prior = previousThread?.path === path && previousThread.owner === owner &&
    previousThread.column.has(column) ? previousThread : null;
  if (!focus && !prior) return null;
  const author = (focal[0]?.meta.handle || prior.author).toLowerCase();
  const group = focus ? explicitId(focus) : prior.group;
  if (prior && (author !== prior.author || group !== prior.group)) prior = null;
  const scrolls = el => /^(auto|scroll|overlay)$/.test(getComputedStyle(el).overflowY);
  if (overlays.length && !region(focus)) {
    // An unnamed status dialog is its own verified column. Its scrolling
    // container must survive virtualization, not merely the outer modal.
    if (focus) {
      for (let p = focus.parentElement; p && column.contains(p); p = p.parentElement) {
        if (!scrolls(p)) continue;
        overlayList ||= p;
        if (p.clientHeight && p.scrollHeight > p.clientHeight + 1) { overlayList = p; break; }
      }
    } else {
      const saved = prior.overlay?.deref();
      if (saved && column.contains(saved) && scrolls(saved) && !kind(saved) && rendered(saved))
        overlayList = saved;
    }
  }
  const scopeKey = el => (el === overlayList ? 'overlay' : kind(el)) + ':' + (explicitId(el) || '');
  const retained = el => !!el && prior?.scopes.get(el) === scopeKey(el);
  const system = el => !el.closest(articleSelector) && (!focus || before(focus,el));
  const area = focus && region(focus);
  // A heading may exist below the viewport long before it is reached.
  // Ignore post contents, controls, sidebars and other named timelines.
  const recommendation = /^(?:discover more|explore more|related posts|suggested posts|more posts|more on x|you might like|recommended for you|more (?:posts )?from .+|descubre más|descubrir más|publicaciones relacionadas|te podría gustar|découvrir plus|découvrez plus|voir plus de posts|mehr entdecken|ähnliche posts|descubra mais|scopri di più|meer ontdekken|daha fazla keşfet|похожие посты|もっと見つける|おすすめ|関連ポスト|더 알아보기|探索更多|发现更多|發現更多|اكتشف المزيد|और खोजें)$/u;
  const terminal = /^(?:end of (?:the |this )?conversation|no more replies|you['’]ve reached the end of (?:the |this )?conversation)$/u;
  const limits = Array.from(column.querySelectorAll('h1,h2,h3,[role="heading"],[role="status"],span')).filter(el => {
    if (!system(el) || el.closest('a,button,[role="button"],[role="link"],' + quoteSelector)) return false;
    const name = threadLabel(label(el));
    if (!recommendation.test(name) && !terminal.test(name)) return false;
    const scope = region(el), groupId = explicitId(el);
    return (!scope || recognized(scope)) && (!groupId || groupId === (group || id)) && rendered(el,false);
  });
  const cutoff = limits.find(el => !region(el) || region(el) === area);
  const scopes = new Set();
  const available = new Set(Array.from(column.querySelectorAll('[aria-label],[aria-labelledby],[data-conversation-id]')).filter(el =>
    !el.closest(articleSelector + ',' + outside) && recognized(el) && rendered(el,false)));
  if (recognized(column)) available.add(column);
  if (overlayList) available.add(overlayList);
  if (focus) {
    if (recognized(area)) scopes.add(area);
    // A separate replies list may be mounted after the expanded post.
    // More than one candidate is ambiguous. Never merge sibling timelines.
    const replies = Array.from(available).filter(el => !el.contains(focus) && before(focus,el) &&
      (!cutoff || before(el,cutoff)) && (kind(el) === 'replies' || kind(el) === 'identified' || !area));
    const lists = replies.filter(el => !replies.some(inner => inner !== el && el.contains(inner)));
    if (lists.length === 1) scopes.add(lists[0]);
    // A retained focal article does not authenticate a replacement reply
    // region. Drop its previous ID/handle map before binding the new list.
    if (prior && (Array.from(scopes).some(el => !retained(el)) ||
        !scopes.size && !prior.focal.has(focus))) prior = null;
  } else {
    for (const el of available) {
      if (!retained(el)) continue;
      const first = candidates.find(c => region(c.row) === el)?.row;
      for (let p = first?.parentElement || el; p; p = p.parentElement) {
        if (p.scrollTop > 0 && (p === document.scrollingElement || scrolls(p))) {
          scopes.add(el);
          break;
        }
      }
    }
    if (!scopes.size) return null;
  }
  const belongs = el => scopes.has(region(el)) || !!focus && area === region(el);
  const boundary = limits.find(el => {
    if (belongs(el)) return true;
    // Some layouts put the recommendations heading just after the
    // conversation rather than inside it. Never cross another timeline.
    if (region(el)) return false;
    const last = Array.from(scopes).filter(section => before(section,el)).at(-1);
    return !!last && !displayed.some(row => before(last,row) && !last.contains(row) && before(row,el));
  });
  const inScope = el => (!boundary || before(el,boundary)) && belongs(el);
  const blocked = prior?.ended && !boundary;
  const reached = boundary && (rendered(boundary) ||
    candidates.some(c => belongs(c.row) && before(boundary,c.row)));
  const pending = !blocked && (column.matches('[aria-busy="true"]') || !!focus?.closest('[aria-busy="true"]') ||
    Array.from(column.querySelectorAll('progress,[role="progressbar"],[aria-busy="true"]')).some(el =>
      system(el) && rendered(el) && inScope(el)));
  // Parent references are structural metadata or a rendered reply marker,
  // never a name, date, quoted permalink or mention in the body of a post.
  const replyTarget = ({row,meta,key}) => {
    const markers = Array.from(row.querySelectorAll('[data-testid="replyingTo"]')).filter(el =>
      meta.own(el) && !meta.content?.contains(el) && rendered(el));
    if (markers.length > 1) return null;
    const marker = markers[0] || Array.from(row.querySelectorAll('div[dir="auto"],span')).find(el =>
      meta.own(el) && !meta.content?.contains(el) && !el.contains(meta.content) &&
      !el.closest('a,button,[role="button"]') && !meta.header?.contains(el) && rendered(el) &&
      /^(?:replying to|en respuesta a|en réponse à|antwort an|respondendo a|in risposta a|в ответ|返信先|답글|回复|回覆|ردًا على)\s*:?\s*@/u.test(threadLabel(el.innerText)));
    const parents = new Set([row.dataset.inReplyToStatusId, row.dataset.inReplyToTweetId,
      row.dataset.replyToId].filter(Boolean));
    const names = new Set(), linked = new Set();
    if (marker) {
      for (const a of marker.querySelectorAll('a[href]')) {
        if (!meta.own(a) || !rendered(a)) continue;
        if (a.origin !== location.origin || a.username || a.password) return null;
        const match = a.pathname.replace(/^\/i\/web\/status\//,'/i/status/').match(/^\/(\w{1,15})(?:\/status\/([1-9]\d{0,19}))?\/?$/);
        if (!match || reservedRoute.test(match[1]) && !(match[1] === 'i' && match[2])) return null;
        if (match[2]) parents.add(match[2]);
        if (match[1] !== 'i') {
          const who = match[1].toLowerCase();
          const shown = label(a).match(/^@(\w{1,15})$/);
          if (shown && shown[1].toLowerCase() !== who) return null;
          names.add(who);
          if (match[2]) linked.add(who);
        }
      }
      for (const tag of label(marker,256).matchAll(/@(\w{1,15})\b/g)) names.add(tag[1].toLowerCase());
    }
    const parent = parents.values().next().value;
    if (parents.size > 1 || linked.size > 1 || parent &&
        (!/^[1-9]\d{0,19}$/.test(parent) || BigInt(parent) >= BigInt(key))) return null;
    return {marker, parent, names, matches: who =>
      (!names.size || names.has(who)) && (!linked.size || linked.has(who))};
  };
  const rows = new Map();
  const ancestorAuthors = new Set(prior?.ancestorAuthors || []);
  // Trace only backward from this exact status. Never admit the preceding
  // list wholesale, or treat it as a source of IDs for the reply pager.
  if (focus && (!area || area === overlayList || kind(area) === 'thread' || kind(area) === 'identified')) {
    const chain = [];
    let child = focal[0];
    const named = kind(area) === 'thread';
    const breaks = Array.from(column.querySelectorAll('h1,h2,h3,[role="heading"],[role="progressbar"],' +
      '[data-testid="tombstone"],[data-testid="showMoreThreads"]')).filter(el =>
      !el.closest(articleSelector) && rendered(el));
    while (chain.length < 8) {
      const hint = replyTarget(child);
      if (!hint || group === child.key) break;
      const {parent,names,marker} = hint;
      const index = candidates.indexOf(child);
      const earlier = candidates.slice(0,index);
      const previous = parent ? earlier.find(c => c.key === parent) : earlier.at(-1);
      if (parent && !previous && child.row === focus && !candidates.some(c => c.key === parent)) {
        // An explicit reply target can be outside the viewport. Do not
        // synthesize an ancestor row or fetch the missing post.
        child.meta.replyTo = parent;
        child.meta.parentOffscreen = true;
        break;
      }
      if (!previous || !previous.meta.status?.[2] || region(previous.row) !== area ||
          candidates.filter(c => c.key === previous.key).length !== 1 ||
          BigInt(previous.key) >= BigInt(child.key) ||
          previous.meta.test('socialContext') ||
          breaks.some(el => before(previous.row,el) && before(el,child.row))) break;
      const who = previous.meta.handle.toLowerCase();
      const conversation = explicitId(previous.row);
      if (conversation && conversation !== group || !hint.matches(who)) break;
      if (!parent) {
        // A named conversation renders a self-thread as contiguous rows
        // without "Replying to". A different author needs their own marker.
        if (!named || (!marker && who !== child.meta.handle.toLowerCase())) break;
        // A row with no readable byline may be a removed intermediate
        // status. Never bridge that gap based on the author alone.
        if (displayed.some(el => before(previous.row,el) && before(el,child.row) &&
            !previous.row.contains(el) && !el.contains(child.row))) break;
        if (marker && (names.size !== 1 || earlier.filter(c =>
            region(c.row) === area && c.meta.handle.toLowerCase() === who).length !== 1)) break;
      }
      child.meta.replyTo = previous.key;
      previous.meta.ancestor = true;
      ancestorAuthors.add(who);
      chain.push(previous);
      child = previous;
    }
    for (const {row,meta} of chain.reverse()) rows.set(row,meta);
  }
  // Include only verified replies from the same retained list. The
  // focal author survives even a recycled /i/status/<id> view. Repeated
  // author names can establish relevance but never a unique parent ID.
  const current = new Map([[id,author]]);
  const recent = new Map(prior?.replies || []);
  const history = new Map([[id,author], ...recent]);
  const anchors = [];
  let capped = false;
  for (const candidate of candidates) {
    const {row,meta,key} = candidate;
    if (row === focus) {
      rows.set(row,meta);
      anchors.push(row);
      continue;
    }
    if (focus && !before(focus,row) || !inScope(row) || current.has(key) || BigInt(key) < BigInt(id)) continue;
    if (blocked && !recent.has(key)) continue;
    const conversationId = explicitId(row);
    if (conversationId && conversationId !== (group || id)) continue;
    const who = meta.handle.toLowerCase();
    if (recent.has(key) && recent.get(key) !== who) return null;
    const hint = replyTarget(candidate);
    if (!hint) continue;
    const {marker,parent,names} = hint;
    const known = retained(region(row)) ? history : current;
    if (parent && (!known.has(parent) || !hint.matches(known.get(parent)))) continue;
    const matches = names.size && !parent ? Array.from(known).filter(([other,handle]) =>
      BigInt(other) < BigInt(key) && hint.matches(handle)) : [];
    if (marker && !parent && !matches.length) continue;
    // Without an explicit target, require the actual conversation region,
    // an active status dialog, or an independently identified conversation.
    if (!parent && !matches.length && !conversationId && !scopes.has(region(row)) &&
        !(focus && overlays.length && !region(row))) continue;
    if (anchors.length === 24) { capped = true; break; }
    if (parent) meta.replyTo = parent;
    else if (names.size === 1 && matches.length === 1 && !ancestorAuthors.has(matches[0][1]))
      meta.replyTo = matches[0][0];
    if (meta.replyTo) meta.parentOffscreen = !current.has(meta.replyTo);
    rows.set(row,meta);
    anchors.push(row);
    current.set(key,who);
    history.set(key,who);
    recent.delete(key);
    recent.set(key,who);
  }
  const bound = new WeakMap();
  for (const el of scopes) bound.set(el,scopeKey(el));
  const wrappers = new WeakMap(), proofs = new WeakMap();
  for (const row of anchors) {
    const meta = rows.get(row);
    const links = [meta.by,meta.link].filter(Boolean).map(a => ({
      node:new WeakRef(a), parent:new WeakRef(a.parentElement), path:a.pathname
    }));
    const detail = !meta.link && (meta.time || meta.content || meta.test('tweetPhoto'));
    proofs.set(row,{links, status:row.dataset.statusId, tweet:row.dataset.tweetId,
      detail:detail ? new WeakRef(detail) : null});
    for (let p = row; p && !wrappers.has(p); p = p.parentElement) {
      const name = p.matches(articleSelector) ? undefined : p.getAttribute('aria-label');
      const ref = p.getAttribute('aria-labelledby');
      const tag = {name,ref,role:p.getAttribute('role'),group:p.dataset.conversationId,
        test:p.getAttribute('data-testid')};
      if (!name && ref && kind(p)) {
        const heading = document.getElementById(ref);
        if (!heading || !column.contains(heading) || heading.closest(articleSelector + ',' + outside) ||
            !heading.matches('h1,h2,h3,[role="heading"]') || heading.innerText.length > 128) break;
        tag.heading = new WeakRef(heading);
        tag.headingRole = heading.getAttribute('role');
        tag.title = heading.innerText;
      }
      // aria-labelledby can name many elements on a single post wrapper.
      // Keep the whole ID list for an exact comparison, including its tail.
      // Other attributes and the resolved heading remain short labels.
      if (Object.entries(tag).some(([key,v]) =>
          typeof v === 'string' && v.length > (key === 'ref' ? 1024 : 128))) break;
      if (p !== column) tag.parent = new WeakRef(p.parentElement);
      wrappers.set(p,tag);
      if (p === column) break;
    }
  }
  const ended = !pending && !capped && !!(reached || prior?.ended);
  globalThis[threadSlot] = {path,owner,author,group,column:new WeakSet([column]),scopes:bound,
    wrappers,proofs,verify:verifyThreadRow,
    overlay:overlayList ? new WeakRef(overlayList) : null,
    focal:new WeakSet(focus ? [focus] : []), anchors:new WeakSet(anchors), ended,
    replies:Array.from(recent).slice(-72), ancestorAuthors:Array.from(ancestorAuthors).slice(-8)};
  return {rows,pending,ended,paged:!focus};
};

// Buttons may show only an icon while the enclosing action group supplies
// an exact reply total. Never take a count from the body or a quoted post.
const replyTotal = (meta, controls, count) => {
  const term = /(?:repl(?:y|ies)|respuestas?|réponses?|antwort(?:en)?|rispost[ae]|respostas?|reacties?|yanıt(?:lar)?|odpowiedzi?|ответ(?:а|ов)?|返信|답글|回复|回覆|الردود|ردود|जवाब)/iu;
  const number = raw => {
    const text = threadDigits(raw);
    const word = text.match(term);
    if (!word) return null;
    return text.slice(0,word.index).match(/(?:^|\s)(\d[\d,.\u00a0\u202f]*[KMB]?)\s*(?:件の)?$/i)?.[1] ||
      text.slice(word.index + word[0].length).match(/^\s*[:(,]?\s*(\d[\d,.\u00a0\u202f]*[KMB]?)/i)?.[1];
  };
  const control = meta.test('reply') || controls.find(el => term.test(el.getAttribute('aria-label') || ''));
  const group = meta.find('[role="group"][aria-label]');
  return number(control?.getAttribute('aria-label') || '') ||
    number(group?.getAttribute('aria-label') || '') || count(control);
};
