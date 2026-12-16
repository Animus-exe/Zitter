  const path = location.pathname;
  if (window.top !== window || location.origin !== 'https://x.com') return 'null';
  const conversationId = value =>
    value.match(/^\/(?:i\/chat|messages)\/([1-9]\d{0,19}(?:-[1-9]\d{0,19})?)\/?$/)?.[1];
  if (expected.route) {
    if (!conversationId(path) || path !== expected.route) return 'changed';
  } else if (!/^\/(?:i\/chat|messages)\/?$/.test(path)) return 'null';
  const visible = el => {
    if (!el || el.closest('[hidden],[inert],[aria-hidden="true"]')) return false;
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || r.right <= 0 || r.bottom <= 0 ||
        r.top >= innerHeight || r.left >= innerWidth) return false;
    for (let p = el; p; p = p.parentElement) {
      const s = getComputedStyle(p);
      if (s.visibility !== 'visible' || s.display === 'none' || s.opacity === '0') return false;
      if (p !== el && (s.overflowX !== 'visible' || s.overflowY !== 'visible')) {
        const box = p.getBoundingClientRect();
        if (s.overflowX !== 'visible' && (r.right <= box.left || r.left >= box.right)) return false;
        if (s.overflowY !== 'visible' && (r.bottom <= box.top || r.top >= box.bottom)) return false;
      }
    }
    return true;
  };
  const shown = (root, selector) => Array.from(root.querySelectorAll(selector)).filter(visible);
  const logRoot = '[role="log"],[data-testid="DmScrollerContainer"],[data-testid="conversationTimeline"]';
  const messagesArea = '[role="list"][aria-label="Messages" i],[role="region"][aria-label="Messages" i]';
  const logSelector = logRoot + ',' + messagesArea;
  const messageBody = '[data-message-id],[data-testid="messageEntry"],[data-testid="messageText"],' +
    '[data-testid="quotedMessage"],[data-message-sender],[data-direction="incoming"],[data-direction="outgoing"]';
  const cardMarker = '[data-testid="conversation" i],[data-testid="conversationItem" i],' +
    '[data-testid="dmConversation" i]';
  const cardLinks = 'a[href],[role="link"][href],[role="link"][data-href]';
  // X can replace the entire navigation shell with a PIN screen. Identify
  // only its structure, never the contents of an input, draft or message.
  const privateArea = logSelector + ',' + messageBody + ',' + cardMarker +
    ',article,nav,aside,blockquote,[role="article"],[role="listitem"],[role="search"],[role="searchbox"],' +
    '[contenteditable]:not([contenteditable="false"])';
  if (shown(document, 'input[type="password" i],input[autocomplete~="one-time-code" i]').length)
    return 'locked';
  const fields = shown(document, 'input:not([type]),input[type="text" i],input[type="tel" i],' +
    'input[type="number" i],[role="textbox"]:not(textarea)').filter(el => !el.closest(privateArea) &&
      !el.matches('[placeholder*="search" i],[aria-label*="search" i]'));
  if (fields.some(el => ['aria-label','placeholder'].some(name =>
      /\b(?:pin|passcode)\b/i.test(el.getAttribute(name) || ''))))
    return 'locked';
  // A separate span may label a single text field. When X masks the
  // entire field require a second, visible recovery control instead.
  const plainPrompt = fields.length || Array.from(document.querySelectorAll('button,[role="button"]')).some(el =>
    !el.closest(privateArea + ',a,[role="link"]') && visible(el) &&
    /^(?:forgot|reset) (?:your )?(?:pin|passcode)\??$/i.test((el.getAttribute('aria-label') || el.innerText || '').trim()));
  const prompt = /\b(?:enter|set up|create|confirm|verify|reset|choose|unlock|use)\b.{0,48}\b(?:pin|passcode)\b/i;
  const lockTitle = 'h1,h2,h3,[role="heading"],[role="status"],label';
  for (const el of document.querySelectorAll(plainPrompt ? lockTitle + ',span,p,div' : lockTitle)) {
    if (!el.matches(lockTitle) && (el.childElementCount || !el.firstChild) ||
        el.closest(privateArea + ',a,[role="link"],button,[role="button"],[role="textbox"],textarea') ||
        el.querySelector('input,textarea,[contenteditable],' + privateArea) || !visible(el)) continue;
    const text = (el.innerText || '').trim();
    if (text.length <= 180 && prompt.test(text)) return 'locked';
  }
  const modal = shown(document, 'dialog[open],[role="dialog"],[aria-modal="true"]').length > 0;
  const identity = identifyOwner();
  if (!identity) return modal ? 'blocked' : 'null';
  const {handle} = identity;
  if (handle.toLowerCase() !== expected.handle.toLowerCase()) return 'mismatch';
  if (expected.id) {
    const id = identity.user?.querySelector('[data-testid="UserId"]');
    if (!identity.shell(id)) return modal ? 'blocked' : 'null';
    if (id.innerText.trim() !== expected.id) return 'mismatch';
  }
  if (modal) return 'blocked';
  const mains = shown(document, 'main,[role="main"]');
  if (mains.length !== 1) return 'null';
  const main = mains[0];
  const blockedCard = logRoot + ',' + messageBody + ',article,[role="article"],[role="dialog"],[role="menu"],' +
    '[role="tooltip"],[role="complementary"],aside,blockquote,form,[role="textbox"],' +
    '[contenteditable]:not([contenteditable="false"]),[data-is-request="true"],[data-testid*="messageRequest" i]';
  const blocked = blockedCard + ',' + messagesArea;
  const headings = Array.from(main.querySelectorAll('h1,h2,[role="heading"],[role="status"]'))
    .filter(el => visible(el) && !el.closest(blocked + ',a,[role="link"],[role="listitem"],' + cardMarker));
  // A Messages list can mean either the inbox or a transcript. A bare
  // conversation link in a message must never become an inbox entry.
  const inboxAreas = new Set(Array.from(main.querySelectorAll(messagesArea))
    .filter(el => el.querySelector(cardMarker) && !el.querySelector(logRoot + ',' + messageBody)));
  const paths = new Map();
  const cardPath = card => paths.get(card);
  const activeCard = '[aria-current="page"],[aria-current="true"],[aria-selected="true"]';
  for (const card of main.querySelectorAll(cardLinks)) {
    if (card.closest(blockedCard) || card.querySelector(logRoot + ',' + messageBody)) continue;
    let route;
    if (card.matches('a[href]')) {
      if (card.origin !== location.origin || card.username || card.password) continue;
      route = card.pathname;
    } else {
      // Only an explicit, local destination is evidence. Never construct a
      // URL from a display name, a conversation ID or a profile link.
      route = card.getAttribute('href') || card.dataset.href;
      if (!route || card.querySelector(cardLinks) || card.closest('a[href]')) continue;
    }
    const key = conversationId(route);
    if (!key || !visible(card)) continue;
    const marked = card.closest(cardMarker);
    const area = card.closest(messagesArea);
    if (area && (!marked || !area.contains(marked) || !inboxAreas.has(area))) continue;
    const row = card.closest('[data-conversation-id]');
    if (row && row.dataset.conversationId !== key ||
        card.hasAttribute('data-href') && card.dataset.href !== route) {
      if (expected.route && card.closest(activeCard)) return 'changed';
      continue;
    }
    paths.set(card,route);
  }
  const cards = Array.from(paths.keys());
  // Keep name and preview text separate from any open transcript.
  const linesFor = card => {
    let text = '';
    const visit = (el, depth) => {
      if (depth > 20 || text.length >= 1200) return;
      if (el.nodeType === Node.TEXT_NODE) {
        text += el.nodeValue.replace(/\s+/g, ' ').slice(0, 1200);
        return;
      }
      if (el.nodeType !== Node.ELEMENT_NODE ||
          el.matches(blocked + ',time,svg,script,style,textarea,input,select') ||
          el !== card && el.matches('button,[role="button"]') ||
          !visible(el)) return;
      if (el.tagName === 'IMG') text += inlineEmoji(el);
      if (el.tagName === 'BR') text += '\n';
      for (const child of el.childNodes) visit(child, depth + 1);
      if (el.matches('div,p,[dir="auto"]')) text += '\n';
    };
    visit(card, 0);
    return text.split('\n').map(s => s.trim()).filter(s => s && !/^[·•●]$/.test(s));
  };
