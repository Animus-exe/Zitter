// Bound to the current signed-in account, one route and one original post.
// Retain only weak DOM references for the lifetime of this review.
if (location.pathname.toLowerCase() !== '/' + request.author.toLowerCase() + '/status/' + request.id ||
    location.search || location.hash || main.length !== 1 || dialogs.length) return 'missing';
const rows = onPost(request);
if (!rows.length) return 'missing';
if (rows.length !== 1) return 'ambiguous';
const {row, meta} = rows[0];
const options = [];
for (const node of findAll(row, 'button,[role="button"]')) {
  if (!meta.own(node) || row.contains(node.closest('div[lang],[data-testid="tweetText"]'))) continue;
  if (!node.hasAttribute('data-testid') && !node.closest('[role="group"]')) continue;
  const value = repostState(node);
  if (value === 'conflict') return 'ambiguous';
  if (value !== null) options.push({node,value});
}
if (options.length !== 1) return options.length ? 'ambiguous' : 'missing';
const {node,value} = options[0];
const key = Symbol.for('dev.zitter.repost-review');
const previous = globalThis[key];
const menus = findAll(document, '[role="menu"]').filter(m => !m.closest('article,[role="article"],aside'));
const hit = el => enabled(el) && getComputedStyle(el).pointerEvents !== 'none';
if (request.step === 'inspect') {
  if (previous || menus.length || !hit(node)) return 'ambiguous';
  return value ? 'reposted' : 'original';
}
if (value === request.want) return 'matched';
if (!hit(node)) return 'unavailable';
if (request.step === 'activate') {
  if (previous || menus.length || node.getAttribute('aria-expanded') === 'true') return 'ambiguous';
  globalThis[key] = {nodes: new WeakSet([row,node]), want: request.want, committed:false};
  node.click();
  return 'activated';
}
if (!previous || previous.want !== request.want) return 'mismatch';
if (previous.committed || !menus.length) return 'pending';
if (menus.length !== 1 || !previous.nodes.has(row) || !previous.nodes.has(node)) return 'ambiguous';
const menu = menus[0];
const controls = node.getAttribute('aria-controls');
if (controls && controls !== menu.id) return 'mismatch';
const labelledBy = menu.getAttribute('aria-labelledby')?.trim();
if (labelledBy && !labelledBy.split(/\s+/).includes(node.id)) return 'mismatch';
if (node.getAttribute('aria-expanded') === 'false')
  return request.step === 'check' ? 'pending' : 'mismatch';
const opposite = request.want ? 'unretweetConfirm' : 'retweetConfirm';
const marker = request.want ? 'retweetConfirm' : 'unretweetConfirm';
const add = /^(repost|retweet)$/i;
const undo = /^(undo repost|undo retweet|remove repost)$/i;
const caption = request.want ? add : undo;
const conflicting = request.want ? undo : add;
const items = findAll(menu, '[role="menuitem"],[data-testid="retweetConfirm"],[data-testid="unretweetConfirm"]')
  .filter(item => item.closest('[role="menu"]') === menu && !item.closest('a[href]'));
// X can reuse retweetConfirm for undo. Require a currently reposted
// original and explicit visible undo text before accepting the shared ID.
const sharedUndo = item => !request.want && value === true &&
  item.getAttribute('data-testid') === 'retweetConfirm' && caption.test((item.innerText || '').trim());
const labelsFor = item => [item.innerText, item.getAttribute('aria-label')].filter(Boolean).map(v=>v.trim()).filter(Boolean);
if (items.some(item => (item.getAttribute('data-testid') === opposite && !sharedUndo(item)) ||
    labelsFor(item).some(label => conflicting.test(label)))) return 'mismatch';
const action = items.filter(item => {
  const id = item.getAttribute('data-testid');
  if (id && id !== marker && !sharedUndo(item)) return false;
  const labels = labelsFor(item);
  return labels.length && labels.every(s=>caption.test(s));
});
if (action.length !== 1 || !hit(action[0])) return 'ambiguous';
const item = action[0];
if (request.step === 'check') {
  previous.choice = new WeakSet([menu,item]);
  return 'menu';
}
if (request.step !== 'confirm' || !previous.choice?.has(menu) || !previous.choice.has(item)) return 'mismatch';
previous.committed = true;
item.click();
return 'pressed';
