// Only explicit edit, upload and submission flows include these commands.
const sameOwner = () => {
  const active = identifyOwner();
  const id = active?.user?.querySelector('[data-testid="UserId"]');
  return active && active.handle.toLowerCase() === owner.handle.toLowerCase() &&
    (!owner.id || active.shell(id) && id.innerText.trim() === owner.id);
};
// Focusing a reply can reveal its recipients or re-render the post. Check
// again before passing any text or files into the page.
const sameTarget = () => {
  if (!target) return true;
  const matches = onReviewedPost(reply);
  if (matches.length !== 1 || matches[0].row !== target ||
      !root.contains(scope) || !before(target,editor) || interveningPost() ||
      nestedIn(editor) !== nested || nestedIn(button) !== nested ||
      (nested ? !replyControl(editor) || !replyControl(button) : !outside(editor) || !outside(button)) ||
      !sameRecipient(scope, editor, reply)) return false;
  const {bars,actions} = replyBar(matches[0]);
  return (!bar || bars.includes(bar) && before(bar,scope) && !bar.contains(scope)) &&
    actions.length <= 1 && actions.every(enabled);
};
if (step === 'prepare') {
  if (value(editor) !== '') return 'ambiguous';
  editor.focus({preventScroll:true});
  if (!sameOwner()) return 'account';
  if (document.activeElement !== editor || !editor.isConnected || !visible(editor) ||
      value(editor) !== '' || unsafeScope() || location.pathname !== path || location.search || location.hash ||
      !scope.contains(editor) || !scope.contains(button) || !sameTarget()) return 'mismatch';
  // One ordinary plain-text edit, never a submit, clipboard or key event.
  if ((text && !document.execCommand('insertText', false, text)) || !editor.isConnected ||
      value(editor) !== text || unsafeScope(true)) return 'mismatch';
  const review = {nodes:new WeakSet([editor, scope, ...(target ? [target] : [])]), path,
    review:request.review, reply:!!target, quote:!!quote, pressed:false};
  if (media) {
    if (!sameOwner()) return 'account';
    if (location.pathname !== path || location.search || location.hash || !visible(editor) ||
        !scope.contains(editor) || !scope.contains(button) || !visible(button) ||
        photoInput(scope, form, media.count, nested) !== picker || !sameTarget()) return 'mismatch';
    return uploadPhotos(key, review, media, picker, scope, button);
  }
  globalThis[key] = review;
  return 'prepared';
}

if ((step !== 'send' && step !== 'media') || !previous || previous.reply !== !!target || !previous.nodes.has(editor) || !previous.nodes.has(scope) ||
    (target && !previous.nodes.has(target)) || value(editor) !== text) return 'mismatch';
if (media) {
  const result = photoStatus(previous, scope, form, editor, button, step === 'send');
  if (step === 'media' || result !== 'prepared') return result;
}
if (!enabled(button) || getComputedStyle(button).pointerEvents === 'none') return 'ambiguous';
// A re-render can replace a link with a new node for the same old post.
// Retain only decimal IDs and weak references until this review is dropped.
const links = document.querySelectorAll('a[href*="/status/"]');
previous.before = new WeakSet([...document.querySelectorAll(toastSelector), ...links]);
previous.ids = new Set();
for (const link of links) {
  const id = link.pathname?.match(/\/status\/([1-9]\d{15,19})(?:\/|$)/)?.[1];
  if (id) previous.ids.add(id);
}
previous.started = Date.now();
previous.pressed = true;
button.click();
return 'pressed';
