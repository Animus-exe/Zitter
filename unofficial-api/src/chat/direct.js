// A paired, selected chat must have independent, current evidence of the
// recipient in the inbox and the conversation pane. Never choose a person.
if (location.search || location.hash) return 'changed';
const pair = id.split('-');
const uid = identity.user?.querySelector('[data-testid="UserId"]');
const ownId = expected.id || (identity.shell(uid) ? uid.innerText.trim() : '');
if (pair.length !== 2 || pair[0] === pair[1] || ownId && !pair.includes(ownId)) return 'changed';
const peerId = ownId && pair.find(value => value !== ownId);
const selected = cards.filter(card => conversationId(cardPath(card)) === id);
if (selected.length !== 1) return 'ambiguous';
const card = selected[0];
if (!card.matches('a[href]') || card.pathname !== path || card.search || card.hash ||
    !active.length && !markers.length || linesFor(card)[0] !== request.recipient) return 'changed';
if (cards.some(other => other !== card && (linesFor(other)[0] === request.recipient ||
    conversationId(cardPath(other)) === pair[1] + '-' + pair[0]))) return 'ambiguous';
// The inbox and transcript readers already include inline emoji in names.
// Require the same complete rendered name here, including the first code
// point past the length limit so a truncated name can never match.
const displayName = el => richText(el,97);
const titles = headings.filter(el => !el.matches('[role="status"]') &&
  !el.closest(logSelector) && displayName(el) === request.recipient);
if (titles.length !== 1) return 'ambiguous';
const title = titles[0];
const before = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
if (!before(title,log)) return 'changed';
const editors = shown(main,'textarea,[contenteditable="true"],[contenteditable="plaintext-only"],[role="textbox"]')
  .filter(el => !el.closest(logSelector + ',nav,aside,[role="search"],[role="searchbox"]'));
if (editors.length !== 1) return editors.length ? 'ambiguous' : 'missing';
const editor = editors[0];
const plain = editor.tagName === 'TEXTAREA';
const field = editor.getAttribute('data-testid');
const labels = [editor.getAttribute('aria-label'),editor.getAttribute('placeholder')].filter(Boolean);
if (!plain && (!editor.isContentEditable || !editor.matches('[role="textbox"]')) ||
    editor.closest('article,blockquote,a[href],button,[role="button"],[role="menu"]') ||
    !before(log,editor) || editor.readOnly || editor.matches('[aria-readonly="true"]')) return 'ambiguous';
const knownField = /^(?:dmComposerTextInput|dmComposerTextArea|messageInput)$/i.test(field || '');
const messageLabel = label => /^(?:(?:start a new|write a|type a|send a|direct) )?message(?: text)?[.…]?$/i.test(label.trim());
if (!knownField && (!labels.length || !labels.every(messageLabel)) ||
    labels.some(label => /\b(password|code|search|passcode|pin|unlock|post|email)\b/i.test(label))) return 'missing';
const enabled = el => !el.matches(':disabled,[inert],[aria-disabled="true"]') &&
  !el.closest('[inert],[aria-disabled="true"],a[href]') && getComputedStyle(el).pointerEvents !== 'none';
if (!enabled(editor)) return 'missing';
const form = editor.closest('form');
if (editor.form && editor.form !== form || form && (form.getAttribute('action') ||
    form.target && form.target !== '_self' || form.method.toLowerCase() === 'dialog')) return 'ambiguous';
const controls = shown(form || main,'button,[role="button"],input[type="submit"]')
  .filter(el => !el.closest(logSelector + ',aside,nav,[role="menu"],[role="search"]'));
const buttons = [];
for (const el of controls) {
  const names = [el.innerText, el.getAttribute('aria-label'), el.getAttribute('title')]
    .filter(Boolean).map(s => s.trim()).filter(Boolean);
  const name = s => /^send(?: (?:direct )?message)?$/i.test(s);
  const marker = /^(?:dmComposerSendButton|sendMessageButton)$/i.test(el.getAttribute('data-testid') || '');
  const submit = form && el.form === form && el.type === 'submit';
  if (!marker && !submit && !names.some(name)) continue;
  if (el.tagName === 'INPUT' || !marker && !names.length || !names.every(name) ||
      el.matches('[formaction],[formtarget],[formmethod],[type="reset"]') ||
      el.closest('a[href]') || el.closest('form') !== form || el.form && el.form !== form ||
      editor.contains(el) || el.contains(editor) || !before(editor,el)) return 'ambiguous';
  buttons.push(el);
}
if (buttons.length !== 1) return buttons.length ? 'ambiguous' : 'missing';
const button = buttons[0];
const shared = (a,b) => {
  let root = a;
  while (root && !root.contains(b)) root = root.parentElement;
  return root && main.contains(root) ? root : null;
};
const scope = form || shared(editor,button);
if (!scope || scope.contains(log) || scope.contains(title)) return 'ambiguous';
const pane = shared(scope,log);
if (!pane || !pane.contains(title) || pane.contains(card) && pane !== main) return 'changed';
if (headings.some(el => el !== title && pane.contains(el) && !el.matches('[role="status"]') &&
    !(pane === main && /^(?:chat|messages|direct messages|inbox)$/i.test(el.innerText.trim())))) return 'ambiguous';
for (const node of [card,title,editor,button]) {
  for (let p = node; p && main.contains(p); p = p.parentElement) {
    if (p.hasAttribute('data-conversation-id') && p.dataset.conversationId !== id) return 'changed';
    if (p.matches('[data-group-id],[data-is-group="true"],[data-conversation-type="group" i],[data-is-request="true"]')) return 'changed';
    if (p.hasAttribute('data-recipient-id') && (!peerId || p.dataset.recipientId !== peerId)) return 'changed';
  }
}
const group = '[data-testid*="groupAvatar" i],[aria-label*="group chat" i],[aria-label*="group conversation" i],[data-group-id],[data-testid*="messageRequest" i]';
if (shown(card,group).length || shown(pane,group).some(el => !el.closest('a[href]')) ||
    shown(pane,'[role="heading"],h1,h2,[aria-label]').some(el =>
      !el.closest(logSelector + ',a[href]') && /^\d+ (members|participants|people)$/i.test((el.getAttribute('aria-label') || el.innerText).trim()))) return 'ambiguous';

// Reject staged attachments, quoted replies, polls and a second input.
// A dormant hidden file picker with no selected files is not an attachment.
if (scope.querySelector('img,video,audio,canvas,iframe,object,embed,[data-testid*="attachment" i],[data-testid="quotedMessage"],[aria-label^="Remove media" i],[aria-label^="Remove attachment" i],[aria-label^="Remove photo" i],[aria-label^="Remove image" i]') ||
    editor.querySelector('svg,[contenteditable="false"],[hidden],[aria-hidden="true"],a[href]') ||
    shown(scope,'input:not([type="file"]):not([type="hidden"]),select').length ||
    Array.from(scope.querySelectorAll('input[type="file"]')).some(el => el.files?.length) ||
    form && Array.from(form.elements).some(el => !form.contains(el))) return 'ambiguous';
const deliveryProblem = /\b(?:error|pending|sending|retry|failed|undelivered|not sent|not delivered|couldn[’']t send)\b/i;
const failed = root => {
  const signals = '[role="alert"],[aria-invalid="true"],[aria-busy="true"],[role="progressbar"],progress,[data-testid*="failed" i],[data-testid*="error" i]';
  if (root.matches(signals) || shown(root,signals).length) return true;
  for (const el of [root,...shown(root,'[data-status],[data-message-status],[role="status"],[aria-label]')]) {
    for (const attr of ['data-status','data-message-status']) {
      const value = el.getAttribute(attr);
      if (value !== null && !/^(?:sent|delivered|read|received|success)$/i.test(value.trim())) return true;
    }
    const label = el.getAttribute('aria-label') || (el.matches('[role="status"]') && el.innerText) || '';
    if (deliveryProblem.test(label)) return true;
  }
  return false;
};
const value = () => {
  if (plain) return editor.value;
  const blocks = Array.from(editor.querySelectorAll('[data-block="true"]'));
  const raw = node => !node.textContent && /^\n?$/.test(node.innerText) ? '' : node.innerText;
  return blocks.length ? blocks.map(raw).join('\n') : raw(editor);
};

const entries = shown(log,'[data-message-id]').filter(el => !el.closest(excluded));
if (!entries.length) return 'missing';
const ids = new Set();
let conflict = failed(scope) || shown(document,'[role="alert"],[role="status"],[data-testid="toast"]')
  .some(el => el.matches('[role="alert"]') || deliveryProblem.test(el.innerText));
const history = [];
for (const entry of entries) {
  const key = entry.dataset.messageId;
  if (!/^[1-9]\d{0,19}$/.test(key) || ids.has(key) || entry.querySelector('[data-message-id]')) {
    conflict = true;
    continue;
  }
  ids.add(key);
  const direction = entry.dataset.direction;
  const mine = direction === 'outgoing' || entry.dataset.isOwn === 'true';
  const incoming = direction === 'incoming' || entry.dataset.isOwn === 'false';
  const senderId = entry.dataset.senderId;
  const senders = shown(entry,'[data-message-sender],[data-testid="messageSender"]')
    .filter(el => !el.closest(excluded));
  const by = senders.length ? displayName(senders[0]) : entry.dataset.messageSender || '';
  const named = mine ? by.toLowerCase() === '@' + handle.toLowerCase() ||
    !!ownId && senderId === ownId && by === 'You' : by === request.recipient;
  if (mine === incoming || senders.length > 1 || !named || senderId && senderId !== (mine ? ownId : peerId) ||
      failed(entry)) {
    conflict = true;
    continue;
  }
  history.push({key,mine,entry});
}
if (!history.length || conflict) return request.step === 'check' ? 'pending' : 'ambiguous';
return {
  nodes:[main,pane,log,card,title,scope,editor,button], log, editor, button, plain, value,
  enabled:enabled(button), visible, shown, history, entrySelector, inlineEmoji
};
