// Diagnostic only. Report layout categories, never accessible names, text,
// links, actor identifiers, or a suggested destination to activate.
const inspectHeader = column => {
  const first = Array.from(column.querySelectorAll(articleSelector)).find(el =>
    visible(el) && topLevelPost(el) && el.getBoundingClientRect().bottom > 0);
  if (!first) return 'no-rows';
  const row = first.getBoundingClientRect();
  const actionable = '[role="tab"],button,[role="button"],a[href],[role="link"]';
  const exclude = tabOutside + ',[role="feed"],[data-testid="tweetText"],[data-testid="UserCell"],' +
    '[data-testid="trend"],[data-testid="tweetTextarea_0"],[role="listbox"],[role="textbox"]';
  const inHeader = node => {
    if (node.closest(exclude) || identity.nav?.contains(node)) return false;
    const r = node.getBoundingClientRect();
    const mid = r.left + r.width / 2;
    return r.width && r.height && r.top < 180 && r.bottom > 0 && mid >= row.left && mid <= row.right &&
      (r.bottom <= row.top + 2 || !!(node.compareDocumentPosition(first) & Node.DOCUMENT_POSITION_FOLLOWING)) &&
      visible(node);
  };
  const isTab = name => name === 'for you' || name === 'following';
  const controls = Array.from(document.querySelectorAll(actionable)).filter(inHeader);
  const labeled = controls.filter(node => isTab(tabName(node)));
  const selected = node => node.matches('[aria-selected="true"],[aria-pressed="true"],' +
    '[aria-current="page"],[aria-current="true"],[aria-checked="true"]');
  if (labeled.length === 2 && tabName(labeled[0]) !== tabName(labeled[1])) {
    if (labeled.filter(selected).length !== 1) return 'pair-no-state';
    if (labeled.every(n => n.matches('a[href]'))) return 'link-pair';
    if (labeled.every(n => n.matches('button,[role="button"]'))) return 'button-pair';
    return 'mixed-pair';
  }
  if (labeled.length === 1) {
    return labeled[0].matches('[aria-haspopup],[aria-expanded]') ? 'one-menu' : 'one-label';
  }
  const canonical = new Set();
  for (const el of document.querySelectorAll('span,div[dir="auto"],[role="heading"]')) {
    if (el.childElementCount || !isTab(homeLabel(el.textContent)) || !inHeader(el)) continue;
    canonical.add(homeLabel(el.textContent));
  }
  if (canonical.size === 2) return 'nested-labels';
  if (canonical.size === 1) return 'nested-label';
  if (controls.some(n => n.matches('[role="tab"]'))) return 'different-labels';
  if (controls.some(n => n.matches('[aria-haspopup],[aria-expanded]'))) return 'header-menu';
  if (controls.length) return 'header-controls';
  return document.visibilityState === 'hidden' ? 'covered-header' : 'no-header';
};
