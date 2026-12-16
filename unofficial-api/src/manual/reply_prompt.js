// One short-lived capability in the review's isolated content world.
// A new inspection invalidates the previous offer. After an activation
// attempt this document can only be read, even if the prompt stays put.
const promptSlot = Symbol.for('dev.zitter.inline-reply-prompt');
const offered = request.step === 'expand' ? openingOffer : globalThis[promptSlot];
if (request.step === 'inspect' && offered) delete globalThis[promptSlot];
const samePrompt = nodes => offered && offered.handle === owner.handle && offered.id === owner.id &&
  offered.author === reply.author && offered.post === reply.id && nodes.every(el => offered.nodes.has(el));

const inlineReplyPrompt = () => {
  if (offered === null || !target || !visible(parents[0].meta.by) ||
      findAll(root,editorSelector + ',[contenteditable="true"],[contenteditable="plaintext-only"]').length ||
      findAll(document,'[role="menu"],[role="listbox"]').length) return null;
  const {meta} = parents[0];
  // The post action bar establishes the lower boundary of its body. An
  // explicitly disabled action is distinct from an empty form's submit.
  const {bars, actions} = controls;
  if (bars.length !== 1) return null;
  const bar = bars[0];
  if (actions.length > 1 || actions.some(el => !bar.contains(el) || !enabled(el))) return null;

  // Confine both controls to the region after this action bar and before
  // the next post. A caption or quoted prompt never qualifies.
  const next = findAll(root,articleSelector).find(row => topLevelPost(row) &&
    !target.contains(row) && !row.contains(target) && before(target,row));
  const forbidden = unrelated + ',[data-testid="tweetText"],[role="menu"],[role="search"],' +
    'form,a[href],[role="link"],label,[contenteditable],[aria-busy="true"]';
  const allowed = el => (outside(el) || replyControl(el)) && before(bar,el) &&
    !bar.contains(el) && (!next || before(el,next)) &&
    !meta.content?.contains(el) && !el.closest(forbidden);
  const prompts = Array.from(root.querySelectorAll('div,span')).filter(el =>
    !el.childElementCount && el.textContent.trim() === 'Post your reply' &&
    !el.closest('button,[role="button"],[role="group"],[aria-disabled="true"],[aria-haspopup]') &&
    allowed(el) && visible(el));
  if (prompts.length !== 1) return null;
  const prompt = prompts[0];
  const submits = findAll(root,'button,[role="button"]').filter(button => allowed(button) &&
    (button.matches('[data-testid="tweetButtonInline"],[data-testid="tweetButton"]') ||
     [button.innerText,button.getAttribute('aria-label')].some(s => s?.trim() === 'Reply')));
  if (submits.length !== 1) return null;
  const submit = submits[0];
  const test = submit.dataset.testid;
  const label = submit.getAttribute('aria-label')?.trim();
  if (test && test !== 'tweetButtonInline' && test !== 'tweetButton' ||
      submit.innerText.trim() !== 'Reply' || label && label !== 'Reply' ||
      !(submit.matches(':disabled') && !submit.hasAttribute('aria-disabled') ||
        submit.getAttribute('aria-disabled') === 'true') ||
      submit.form || submit.matches('[form],[formaction],[formtarget],[type="reset"]') ||
      !before(prompt,submit) || nestedIn(prompt) !== nestedIn(submit)) return null;

  let scope = prompt.parentElement;
  while (scope !== root && !scope.contains(submit)) scope = scope.parentElement;
  if (scope === root || scope === target || scope.contains(bar) || !allowed(scope) ||
      !/^Post your reply\s*Reply$/.test(scope.innerText.trim()) ||
      scope.querySelector(articleSelector + ',' + quoteSelector +
        ',textarea,input,select,video,iframe,object,[contenteditable],[role="textbox"],[data-testid="attachments"]') ||
      scope.querySelectorAll('button,[role="button"]').length !== 1) return null;
  // The only optional link beside the prompt is the reader's avatar.
  for (const link of scope.querySelectorAll('a[href],[role="link"]')) {
    if (!link.matches('a[href]') || link.href.toLowerCase() !== location.origin + '/' + owner.handle.toLowerCase() ||
        !link.querySelector('img[src^="https://pbs.twimg.com/profile_images/"]')) return null;
  }
  const box = prompt.getBoundingClientRect();
  const x = box.left + box.width/2, y = box.top + box.height/2;
  if (!box.width || !box.height || getComputedStyle(prompt).pointerEvents === 'none' ||
      x < 0 || x >= innerWidth || y < 0) return null;
  // A long parent can put the prompt below the viewport. Inspection
  // never moves the page. Only Open may reveal and hit-test that prompt.
  const below = y >= innerHeight;
  if (!below && document.elementFromPoint(x,y) !== prompt) return null;
  const nodes = [root,target,bar,scope,prompt,submit];
  if (step === 'expand') return samePrompt(nodes) ? activatePrompt(prompt,below) : 'mismatch';
  globalThis[promptSlot] = {handle:owner.handle, id:owner.id, author:reply.author,
    post:reply.id, nodes:new WeakSet(nodes)};
  return 'expandable';
};
