// Inspect one visible, route-matched profile. This code only reads the page;
// a separate, explicitly requested step supplies at most one activation.
if (location.pathname.toLowerCase() !== '/' + request.target.toLowerCase() ||
    location.search || location.hash || main.length !== 1 ||
    owner.handle.toLowerCase() === request.target.toLowerCase()) return 'mismatch';
const label = (el, limit = 128) => el ? Array.from((el.innerText || '').trim()).slice(0, limit).join('') : '';
const info = readProfile(main[0], request.target, true);
if (!info) return 'missing';
if (info === 'conflict' || info.handle !== request.target || info.name !== request.name) return 'mismatch';
if (!info.follow) return 'missing';
const {node, relation} = info.follow;
const initial = request.initial;
if (initial.id !== relation.id || (relation.id && relation.id === owner.id)) return 'mismatch';
if (relation.protected) return 'protected';
const key = Symbol.for('dev.zitter.follow-review');
const previous = globalThis[key];
const scope = JSON.stringify([owner, request.target, request.name, initial]);
const usable = el => {
  const r = el.getBoundingClientRect();
  return visible(el) && enabled(el) && getComputedStyle(el).pointerEvents !== 'none' &&
    r.width > 0 && r.height > 0 && r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
};
const same = relation.state === initial.state;
const removing = initial.state === 'following';
const sameReview = previous?.scope === scope;
if (request.step === 'inspect') {
  if (dialogs.length) return 'unavailable';
  if (previous) return 'used';
  if (!same || !enabled(node)) return 'unavailable';
  if (!usable(node)) return 'offscreen';
  globalThis[key] = {scope, phase:'ready', nodes:new WeakSet([info.title, info.identityLine || info.title, node])};
  return 'ready';
}
if (!sameReview) return 'mismatch';
const sameHeader = previous.nodes.has(info.title) && previous.nodes.has(info.identityLine || info.title) && previous.nodes.has(node);
if (request.step === 'activate' &&
    (previous.phase !== 'ready' || dialogs.length || !sameHeader || !same || !usable(node))) return 'mismatch';
let confirm = null;
if (dialogs.length) {
  // Never infer an unfollow confirmation from a generic Yes button.
  if (!removing || dialogs.length !== 1 || !sameHeader || !same ||
      !['sent','prompt'].includes(previous.phase)) return 'unavailable';
  const modal = dialogs[0];
  const heading = (modal.innerText || '').trim().split('\n')[0].trim().toLowerCase();
  if (heading !== 'unfollow @' + request.target.toLowerCase() + '?') return 'mismatch';
  const choices = findAll(modal, 'button,[role="button"]').filter(el =>
    /^unfollow$/i.test(label(el)) && (!el.getAttribute('aria-label') ||
    /^unfollow$/i.test(el.getAttribute('aria-label').trim())));
  if (choices.length !== 1 || !usable(choices[0])) return 'unavailable';
  confirm = choices[0];
  if (request.step === 'check' && previous.phase === 'sent') {
    previous.phase = 'prompt';
    previous.choice = new WeakSet([modal,confirm]);
    return 'prompt';
  }
  if (request.step !== 'confirm' || previous.phase !== 'prompt' ||
      !previous.choice?.has(modal) || !previous.choice.has(confirm)) return 'mismatch';
}
if (request.step === 'check') {
  if (!['sent','confirmed'].includes(previous.phase)) return 'mismatch';
  if (!removing && relation.state === 'requested') return 'requested';
  if (!usable(node) || same) return 'pending';
  return relation.state === (removing ? 'available' : 'following') ? 'matched' : 'mismatch';
}
