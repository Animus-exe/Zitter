// One review belongs to one isolated WKContentWorld and its companion.
// No credentials, storage, timers or page event handlers are installed.
const {step, text, reply, quote, media} = request;
const path = location.pathname;
const checking = step === 'check';
const modal = path === '/compose/post';
const targetPath = reply && '/' + reply.author.toLowerCase() + '/status/' + reply.id;
const missing = kind => request.explain && step === 'inspect' ? kind : 'missing';
// Some expanded posts put their own activity permalink outside the
// engagement group. A visible first-party link with the exact author and
// status is independent evidence. Never infer the target from the text.
const onReviewedPost = target => onPost(target, undefined, (row, {eligible,normalized}) => {
  const expected = '/' + target.author.toLowerCase() + '/status/' + target.id;
  let evidence = null;
  for (const link of row.querySelectorAll('a[href*="/status/"]')) {
    if (!eligible(link) || !visible(link)) continue;
    const match = normalized(link).match(/^(\/\w{1,15}\/status\/[1-9]\d{0,19})\/(analytics|(?:photo|video)\/[1-4])$/);
    if (!match) continue;
    // Media-only posts can expose their ID solely in their own media link.
    // Do not accept an ordinary text link or a quoted photo as evidence.
    if (match[2] !== 'analytics' && (!reply ||
        !link.querySelector('img[src^="https://pbs.twimg.com/media/"],video[poster]'))) continue;
    if (match[1].toLowerCase() !== expected) return {conflict:true};
    evidence = {link, path:match[1]};
  }
  return evidence;
});
if (location.search || location.hash) return 'mismatch';
if (quote) {
  if (reply || modal) return 'mismatch';
  const source = '/' + quote.author + '/status/' + quote.id;
  if (path !== '/home') {
    if (step !== 'inspect' || path.toLowerCase() !== source.toLowerCase()) return 'mismatch';
    if (main.length !== 1 || dialogs.length) return 'missing';
    const targets = onReviewedPost(quote);
    if (targets.length !== 1) return targets.length ? 'ambiguous' : 'missing';
    return visible(targets[0].meta.by) ? 'verified' : 'missing';
  }
  if (step !== 'inspect' && !text.endsWith('\nhttps://x.com' + source)) return 'mismatch';
}
if (reply ? path.toLowerCase() !== targetPath : !modal && path !== '/home') return 'mismatch';
const key = Symbol.for('dev.zitter.one-text-review');
const previous = globalThis[key];
if (checking && !previous?.pressed) return 'pending';
if (!checking && (previous?.pressed || (step !== 'send' && step !== 'media' && previous))) return 'ambiguous';
if (previous && (previous.review !== request.review || previous.path !== path ||
    previous.quote !== !!quote || !!previous.media !== !!media)) return 'mismatch';
if (media && (quote || (previous && (previous.media.binding !== media.binding ||
    previous.media.path !== path || previous.reply !== !!reply)))) return 'mismatch';

if (dialogs.length > 1 || (!modal && dialogs.length)) return 'ambiguous';
if (modal ? !dialogs.length : !main.length) return missing('column');
if (!modal && main.length !== 1) return 'ambiguous';
const root = modal ? dialogs[0] : main[0];
const unrelated = 'aside,nav,[role="complementary"],[role="navigation"],[data-testid="sidebarColumn"],' + quoteSelector;
const outside = el => !el.closest(articleSelector + ',' + unrelated);
const before = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
// On expanded posts X can mount the reply box inside the selected
// article, below the action bar. A field in another article, a quote or
// the body of a post never qualifies. Check still needs the old editor
// when present, but must also allow a receipt after the row unmounts.
const parents = reply && !checking ? onReviewedPost(reply) : [];
if (reply && !checking && parents.length !== 1) return parents.length ? 'ambiguous' : missing('parent');
const target = parents.length === 1 ? parents[0].row : null;
const nestedIn = el => el.closest(articleSelector);
const replyControl = el => {
  if (!reply || el.closest(unrelated + ',[role="link"],[data-testid="tweetText"],[role="menu"]')) return false;
  const row = nestedIn(el);
  return !!row && (checking ? previous.nodes.has(row) : row === target);
};
// The collapsed prompt and the expanded field must agree on which
// controls belong to the parent. Some posts expose Reply without Like,
// and the production UI can omit testing attributes entirely.
const replyBar = ({row,meta}) => {
  const bars = new Set(), actions = [];
  for (const button of findAll(row,'button,[role="button"]')) {
    if (!meta.own(button) || meta.content?.contains(button) ||
        button.closest(unrelated + ',[role="link"],a[href],form,[role="menu"],[contenteditable],[data-testid="tweetText"]')) continue;
    const group = button.closest('[role="group"]');
    if (!group || !row.contains(group) || !meta.own(group) || !before(meta.by,group)) continue;
    // A plain "Reply" button can also be the disabled submit. Only count
    // that label as an action beside an independently recognized Like.
    const isReply = button.dataset.testid === 'reply' || !button.dataset.testid &&
      /(?:^|[.,] +)reply[.!]?$/i.test(button.getAttribute('aria-label')?.trim() || '') &&
      (button.innerText.trim().toLowerCase() !== 'reply' ||
       findAll(group,'button,[role="button"]').some(b => meta.own(b) && typeof heartState(b) === 'boolean'));
    if (isReply) actions.push(button);
    if (isReply || typeof heartState(button) === 'boolean') bars.add(group);
  }
  return {bars:[...bars],actions};
};
const controls = target && replyBar(parents[0]);
const disabledReply = controls && controls.actions.length === 1 && !enabled(controls.actions[0]);
// The parent article is always checked by onPost. When X also shows an
// editable recipient list, reject a conflicting or expanded audience.
const sameRecipient = (area, edit, reply) => {
  if (!reply) return true;
  const expected = '@' + reply.author.toLowerCase();
  const markers = findAll(area,'[data-testid="replyingTo"],[aria-label^="Replying to" i],a[href]');
  for (const el of markers) {
    if (edit.contains(el)) continue;
    // The composer's avatar can have the account's @handle as its label.
    if (el.matches('a[href]') && !el.innerText.trim() &&
        el.href.toLowerCase() === location.origin + '/' + owner.handle.toLowerCase() &&
        el.querySelector('img[src^="https://pbs.twimg.com/profile_images/"]')) continue;
    const text = [el.innerText, el.getAttribute('aria-label')].filter(Boolean).join(' ');
    const names = text.toLowerCase().match(/@[a-z0-9_]+/g) || [];
    if (names.some(name => name !== expected)) return false;
    if (names.length && el.matches('a[href]') &&
        (el.origin !== location.origin || el.pathname.toLowerCase() !== '/' + expected.slice(1))) return false;
  }
  return true;
};
const editorSelector = '[role="textbox"][contenteditable="true"],[role="textbox"][contenteditable="plaintext-only"],textarea';
const editors = findAll(root, editorSelector).filter(el => (outside(el) || replyControl(el)) &&
  !el.closest('[role="search"],[role="searchbox"],[aria-label*="search" i],[placeholder*="search" i]'));
if (editors.length > 1) return 'ambiguous';
const editor = editors[0];
if (reply && (step === 'inspect' || step === 'expand')) {
  // An editor can appear on its own after an expandable prompt. Verify
  // it through the normal path, but never expand a different post.
  if (step === 'expand' && !samePrompt([root,target])) return 'mismatch';
  if (!editor) {
    const state = inlineReplyPrompt();
    if (state) return state;
    if (step === 'expand') return 'mismatch';
  }
}
// WebKit omits inline images from innerText. Only count an exact visible
// Twemoji asset as text. Ordinary images and hidden runs cannot satisfy
// the check, and the rest of each line must still match WebKit exactly.
const emojiText = img => img.src && !img.srcset &&
  !img.closest('[hidden],[inert],[aria-hidden="true"]') ? inlineEmoji(img) : '';
const exactText = el => {
  const raw = el.innerText;
  if (!el.querySelector('img')) return raw;
  let rendered = '', plain = '';
  const visit = (node, depth) => {
    if (depth > 24 || rendered.length > 560) return false;
    if (node.nodeType === Node.TEXT_NODE || node.nodeName === 'BR') {
      const run = node.nodeName === 'BR' ? '\n' : node.nodeValue;
      rendered += run;
      plain += run;
      return true;
    }
    if (node.nodeType !== Node.ELEMENT_NODE ||
        node.matches('[hidden],[aria-hidden="true"],[inert]')) return false;
    if (node.tagName === 'IMG') {
      const emoji = emojiText(node);
      if (!emoji) return false;
      rendered += emoji;
      return true;
    }
    return node.matches('span,a,strong,b,i,em,div') &&
      Array.from(node.childNodes).every(child => visit(child, depth + 1));
  };
  return Array.from(el.childNodes).every(child => visit(child,0)) && raw === plain ? rendered : null;
};
const value = el => {
  if (el.tagName === 'TEXTAREA') return el.value;
  const blocks = Array.from(el.querySelectorAll('[data-block="true"]'));
  if (blocks.length) {
    // Selecting just Draft.js blocks must never ignore an extra run beside
    // them, even if that run is a correctly sourced inline emoji.
    const inBlock = node => blocks.some(block => block.contains(node));
    if (blocks.some(block => block.querySelector('[data-block="true"]')) ||
        Array.from(el.querySelectorAll('img,br')).some(node => !inBlock(node))) return null;
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      if (walker.currentNode.length && !inBlock(walker.currentNode)) return null;
    }
  }
  const lines = (blocks.length ? blocks : [el]).map(block => {
    const line = exactText(block);
    return !block.textContent && line === '\n' ? '' : line;
  });
  return lines.includes(null) ? null : lines.join('\n');
};
const unsafeEditor = edit => !!edit.querySelector('video,svg,[contenteditable="false"]:not(img),[hidden],[aria-hidden="true"]') ||
  Array.from(edit.querySelectorAll('img')).some(img => !emojiText(img));
const toastSelector = '[role="alert"],[role="status"],[data-testid="toast"]';
const toasts = () => findAll(document, toastSelector).filter(el =>
  outside(el) && !el.closest('[contenteditable],form,a[href],[data-testid="tweetText"]') &&
  /^your (post|reply|tweet) (was|has been) sent[.!]?(?:\s*view)?$/i.test((el.innerText || '').trim()));

if (checking) {
  // A pre-existing success message or old copy of this post is not evidence.
  if (editor && value(editor) !== '') return 'pending';
  if (media && !photosCleared(previous,editor)) return 'pending';
  // Only return an ID, never a page-supplied URL. A generic /i/status
  // permalink needs an independent byline matching the signed-in account.
  const ownerName = owner.handle.toLowerCase();
  const latest = Date.now() + 30000;
  const receiptId = (link, byline = null) => {
    if (!link || previous.before.has(link) || link.origin !== location.origin ||
        link.href !== location.origin + link.pathname || !visible(link)) return null;
    const match = link.pathname.match(/^\/([a-z0-9_]{1,15}|i\/web)\/status\/([1-9]\d{15,19})\/?$/i);
    if (!match) return null;
    const name = match[1].toLowerCase(), id = match[2];
    if (name !== ownerName && name !== 'i' && name !== 'i/web') return null;
    if (byline && (byline.handle.toLowerCase() !== ownerName || !visible(byline.by) ||
        byline.status?.[2] !== id)) return null;
    if (previous.ids.has(id) || id === reply?.id || id === quote?.id) return null;
    const snowflake = BigInt(id);
    if (snowflake > 18446744073709551615n) return null;
    const created = Number(snowflake >> 22n) + 1288834974657;
    return created >= previous.started && created <= latest ? {id, named:name === ownerName} : null;
  };
  const ids = new Set();
  let sent = false, attributed = false, ambiguous = false;
  const notices = toasts().filter(el => !previous.before.has(el));
  for (const notice of notices) {
    if (notices.some(other => other !== notice && other.contains(notice)) ||
        !reply && /^your reply\b/i.test(notice.innerText.trim())) continue;
    const links = notice.querySelectorAll('a[href]');
    if (!links.length) {
      sent = true;
      continue;
    }
    const link = links[0];
    const receipt = links.length === 1 && outside(link) &&
      /^view$/i.test((link.innerText || '').trim()) && receiptId(link);
    if (receipt) {
      ids.add(receipt.id);
      if (receipt.named) attributed = true;
    } else ambiguous = true;
  }
  if (editor && previous.nodes.has(editor)) {
    for (const row of findAll(root,articleSelector)) {
      if (!topLevelPost(row)) continue;
      const meta = postByline(row);
      const receipt = meta && receiptId(meta.link,meta);
      if (!receipt) continue;
      if (media ? !publishedPhotos(row,meta,text,media.count) :
          !meta.content || !visible(meta.content) || exactText(meta.content) !== text) continue;
      ids.add(receipt.id);
      attributed = true;
    }
  }
  if (attributed && !ambiguous && ids.size === 1) return 'confirmed:' + ids.values().next().value;
  return sent || ids.size ? 'confirmed' : 'pending';
}

if (!editor) {
  if (request.explain && step === 'inspect') {
    if (findAll(root,editorSelector).length) return 'outside';
    if (findAll(root,'[contenteditable="true"],[contenteditable="plaintext-only"]').length) return 'role';
    if (findAll(root,'[role="textbox"]').length) return 'collapsed';
    // Only diagnose a verified parent's missing inline field. Never
    // activate a button or infer eligibility from a post's text.
    if (reply && target) {
      const {meta} = parents[0];
      const after = findAll(root, articleSelector).find(row => topLevelPost(row) &&
        !target.contains(row) && !row.contains(target) && before(target,row));
      const nearby = el => before(target,el) && (!after || before(el,after)) &&
        (outside(el) || replyControl(el)) && !meta.content?.contains(el) &&
        !el.closest('a[href],[role="link"],[role="search"],[role="menu"],[data-testid="tweetText"]');
      if (target.closest('[aria-busy="true"]') ||
          findAll(root,'progress,[role="progressbar"],[aria-busy="true"]').some(el =>
            nearby(el) && !nestedIn(el))) return 'field-pending';
      if (disabledReply) return 'reply-disabled';
      if (Array.from(root.querySelectorAll(editorSelector + ',[data-testid="tweetTextarea_0"]'))
          .some(el => nearby(el) && !visible(el))) return 'field-hidden';
      if (findAll(root,'[data-testid="tweetTextarea_0"]').some(nearby)) return 'collapsed';
    }
  }
  return missing('field');
}
if (disabledReply) return missing('reply-disabled');
const editorId = editor.closest('[data-testid^="tweetTextarea_"]')?.getAttribute('data-testid');
const label = (editor.getAttribute('aria-label') || editor.getAttribute('placeholder') || '').trim();
const form = editor.closest('form');
const multiline = editor.tagName === 'TEXTAREA' && form && editor.form === form &&
  editor.getAttribute('aria-multiline') === 'true' && !!editor.placeholder.trim();
const named = /^(?:(?:post|tweet|reply) text|post your reply|what[’']s happening\??)$/i.test(label);
if (editorId ? editorId !== 'tweetTextarea_0' : !named && !multiline) return missing('label');
if (/password|login|email|message|chat|address/i.test(label)) return 'ambiguous';
if (!enabled(editor) || editor.readOnly || editor.matches('[aria-readonly="true"]') ||
    editor.closest('a[href]') || editor.form && editor.form !== form) return 'ambiguous';
if (form && (form.target && form.target !== '_self' ||
    form.getAttribute('action') && form.action.split('#')[0] !== location.href)) return 'ambiguous';

const nested = nestedIn(editor);
// Only the inline reply immediately after the requested post qualifies.
const interveningPost = () => findAll(root, articleSelector).some(row =>
  topLevelPost(row) && !target.contains(row) && !row.contains(target) &&
  before(target,row) && before(row,editor));
let bar = null;
if (reply) {
  if (controls.actions.length > 1) return 'ambiguous';
  if (!before(target, editor)) return 'mismatch';
  if (nested) {
    const meta = parents[0].meta;
    if (!visible(meta.by) || meta.content?.contains(editor) ||
        !before(meta.by,editor) || !named && !editorId) return 'mismatch';
    const bars = controls.bars.filter(group => !group.contains(editor) && before(group,editor));
    if (bars.length !== 1) return bars.length ? 'ambiguous' : missing('actions');
    bar = bars[0];
  }
  if (interveningPost()) return 'ambiguous';
}

const expected = reply ? 'reply' : 'post';
const candidates = [];
for (const button of findAll(form || root, 'button,[role="button"]')) {
  if (editor.contains(button) || button.contains(editor)) continue;
  if (nested ? !replyControl(button) || !before(editor,button) : !outside(button)) continue;
  const test = button.getAttribute('data-testid');
  const labels = [button.innerText, button.getAttribute('aria-label')].filter(Boolean)
    .map(s => s.trim().toLowerCase()).filter(Boolean);
  const marker = test === 'tweetButton' || test === 'tweetButtonInline';
  // The toolbar's closed calendar icon is not a second submit action.
  if (!marker && button.matches('button[type="button"]') && !button.innerText.trim() &&
      button.getAttribute('aria-label')?.trim().toLowerCase() === 'schedule post' &&
      !button.matches('[aria-expanded="true"],[aria-pressed="true"]')) continue;
  if (!marker && !labels.some(s => /^(post|reply|tweet|post all|schedule post)$/.test(s))) continue;
  if ((test && !marker) || !labels.length || !labels.every(s => s === expected || (!reply && s === 'tweet'))) return 'ambiguous';
  candidates.push(button);
}
if (!candidates.length) return missing('button');
if (candidates.length !== 1) return 'ambiguous';
const button = candidates[0];
let scope = form || editor.parentElement;
if (form !== button.closest('form') || button.form && button.form !== form) return 'ambiguous';
while (scope !== root && !scope.contains(button)) scope = scope.parentElement;
// Never let a post action (including its Reply icon) be the submit button.
if (nested && (scope === target || nestedIn(scope) !== target || scope.contains(bar) ||
    !before(bar,scope) || scope.contains(parents[0].meta.by))) return 'ambiguous';
if (!scope.contains(button) || button.closest('a[href]') || button.matches('[formaction],[formtarget],[type="reset"]') ||
    !(editor.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING)) return 'ambiguous';

// A generated preview is allowed only after the explicit quote edit and
// only if its own byline identifies the chosen post. The literal link must
// still be present in the reviewed text. Reject unrelated attachments.
const unsafeScope = (afterEdit = false) => {
  if (scope.querySelector('canvas,iframe,object,embed,[data-testid="attachments"],[data-testid="pollCreator"],[data-testid="scheduledIndicator"],[aria-label^="Remove media" i]') ||
      Array.from(scope.querySelectorAll('input[type="file"]')).some(el => el.files?.length) ||
      unsafeEditor(editor)) return true;
  const cards = Array.from(scope.querySelectorAll(articleSelector + ',' + quoteSelector));
  let preview = null;
  if (cards.length) {
    if (!afterEdit || !quote) return true;
    const matches = cards.filter(card => {
      const meta = postByline(card);
      return meta?.status?.[2] === quote.id && meta.handle.toLowerCase() === quote.author.toLowerCase() &&
        visible(card) && visible(meta.by) && visible(meta.link);
    });
    if (matches.length !== 1) return true;
    preview = matches[0];
    if (cards.some(card => !card.contains(preview))) return true;
  }
  return Array.from(scope.querySelectorAll('img,video,audio')).some(el =>
    !preview?.contains(el) && !editor.contains(el) &&
    !(el.tagName === 'IMG' && el.src.startsWith('https://pbs.twimg.com/profile_images/')));
};
const attached = media && (step === 'send' || step === 'media');
if (!attached && unsafeScope(step === 'send')) return 'ambiguous';
if (!sameRecipient(scope, editor, reply)) return 'mismatch';
const picker = media && !attached ? photoInput(scope, form, media.count, nested) : null;
if (media && !attached && !picker) return pickers(scope,form).length ? 'ambiguous' : 'missing';
if (step === 'inspect') return value(editor) === '' ? 'ready' : 'ambiguous';
