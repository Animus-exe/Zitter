// One unshared, isolated world per question. Retain only weak node identities
// and a flag indicating one submitted question. Never inspect past chats.
const emptyPage = () => location.origin === 'https://x.com' &&
  /^\/i\/grok\/?$/.test(location.pathname) && !location.search && !location.hash;
if (window !== window.top || location.origin !== 'https://x.com' ||
    !/^\/i\/grok\/?$/.test(location.pathname) || location.hash ||
    location.search && (!read || !/^\?conversation=(?:[1-9]\d{0,19}|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$/i.test(location.search)))
  return 'changed';
const sameAccount = () => {
  const owner = identifyOwner();
  if (!owner || owner.handle.toLowerCase() !== handle.toLowerCase()) return false;
  const userId = owner.user?.querySelector('[data-testid="UserId"]');
  return !id || (owner.shell(userId) && userId.innerText.trim() === id);
};
if (!sameAccount()) return 'account';
const key = Symbol.for('dev.zitter.grok.current-question');
const state = globalThis[key];
if (read && !state?.pressed || !read && state?.pressed) return 'changed';
const visible = el => {
  if (!el || el.closest('[hidden],[inert],[aria-hidden="true"]') || !el.getClientRects().length) return false;
  for (let node = el; node; node = node.parentElement) {
    const css = getComputedStyle(node);
    if (css.display === 'none' || css.visibility !== 'visible' || css.opacity === '0') return false;
  }
  return true;
};
const all = (base, selector) => Array.from(base.querySelectorAll(selector)).filter(visible);
if (all(document, '[role="dialog"],dialog[open],[aria-modal="true"],input[type="password"],input[autocomplete="one-time-code"],iframe[src*="challenge" i]').length)
  return 'blocked';
const columns = all(document,'[data-testid="primaryColumn"]');
const mains = columns.length ? columns : all(document, 'main,[role="main"]');
if (mains.length !== 1) return 'missing';
const root = mains[0];
const excluded = 'aside,nav,header,footer,[role="navigation"],[role="complementary"],[role="search"],[role="menu"],[role="listbox"],[role="tooltip"],[aria-label*="history" i],[data-testid*="history" i],[data-testid="sidebarColumn"],a[href*="conversation="]';
const inChat = el => !el.closest(excluded);
const userRole = '[data-message-author-role="user"],[data-role="user"],[aria-label="Your message" i],[aria-label="You" i],[data-testid="userMessage"],[data-testid="grokUserMessage"]';
const assistantRole = '[data-message-author-role="assistant"],[data-role="assistant"],[data-testid="assistantMessage"],[data-testid="grokResponse"],[aria-label="Grok response" i],[aria-label="Grok answer" i]';
const controls = 'button,[role="button"]';
const inputSelector = 'textarea,[role="textbox"][contenteditable="true"],[contenteditable="plaintext-only"]';
let editor, scope, value, submit, unsafe;
if (!read) {
  if (!emptyPage() || all(root,userRole + ',' + assistantRole).some(inChat)) return 'occupied';
  const fields = all(root,inputSelector).filter(el => inChat(el) &&
    !el.closest('a,article,[role="article"],[role="searchbox"],[placeholder*="search" i],[aria-label*="search" i]'));
  if (fields.length !== 1) return fields.length ? 'ambiguous' : 'missing';
  editor = fields[0];
  const form = editor.closest('form');
  if (editor.readOnly || editor.matches(':disabled,[aria-readonly="true"]') ||
      editor.closest('[aria-disabled="true"]') || editor.form && editor.form !== form ||
      form && (form.target && form.target !== '_self' || form.getAttribute('action') && form.action !== location.href))
    return 'ambiguous';
  const hints = ['placeholder','aria-label','data-placeholder','aria-placeholder'].map(k => editor.getAttribute(k) || '');
  const named = hints.some(t => /^(?:ask (?:grok|anything|a question)|what (?:do you want|would you like) to know|how can i help(?: you)?|message grok|enter (?:your |a )?prompt)[.?!… ]*$/i.test(t.trim()));
  if (!named && !editor.matches('[data-testid="grokInput"],[data-testid="grok-input"]')) return 'missing';
  value = () => editor.tagName === 'TEXTAREA' ? editor.value :
    (!editor.textContent && /^\n?$/.test(editor.innerText) ? '' : editor.innerText);
  const matches = all(form || root, controls).filter(button => {
    if (!inChat(button) || button.closest('article,[role="article"]') || button.contains(editor)) return false;
    const labels = [button.innerText, button.getAttribute('aria-label'),button.title]
      .map(s => (s || '').trim()).filter(Boolean);
    const send = /^(?:ask(?: grok)?|send(?: (?:message|prompt|question|query))?|submit(?: (?:message|prompt|question|query))?)(?: \(enter\))?$/i;
    if (labels.length) return labels.every(s => send.test(s));
    return button.matches('[data-testid="grokSendButton"],[data-testid="grok-send-button"]') ||
      form && button.form === form && button.matches('button[type="submit"]');
  });
  if (matches.length > 1) return 'ambiguous';
  submit = matches[0];
  if (submit && (submit.closest('a[href]') || submit.closest('form') !== form ||
      submit.form && submit.form !== form || submit.matches('[formaction],[formtarget],[type="reset"]') ||
      !(editor.compareDocumentPosition(submit) & Node.DOCUMENT_POSITION_FOLLOWING))) return 'ambiguous';
  scope = form || editor.parentElement;
  while (!form && submit && scope !== root && !scope.contains(submit)) scope = scope.parentElement;
  if (!form && (scope === root || !submit)) return 'missing';
  unsafe = () => scope.querySelector('img,video,audio,canvas,iframe,object,embed,[data-testid*="attachment" i],[aria-label*="Remove file" i],[aria-label*="Remove media" i]') ||
    editor.querySelector('[contenteditable="false"],[hidden],svg,[aria-hidden="true"]') ||
    Array.from(scope.querySelectorAll('input[type="file"]')).some(el => el.files?.length);
  if (unsafe()) return 'ambiguous';
}
