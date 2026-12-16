// X mounts Home tabs either in the reading column or in a separate
// sticky header. Detached controls require a matching pair aligned with
// the actual feed, above the rows, on the exact Home route.
const homeLabel = value => (value || '')
  .replace(/[\u061c\u200e\u200f\u2066-\u2069]/gu,'').trim().replace(/\s+/gu,' ').toLowerCase();
const tabName = node => {
  const text = homeLabel(node.innerText);
  const aria = homeLabel(node.getAttribute('aria-label'));
  if (!text || !aria || text === aria) return text || aria;
  // Accept a numeric badge only when a separate exact label agrees.
  // A prefix, custom list or conflicting accessible name can't select Home.
  const badge = /^(for you|following) (?:\([0-9]{1,4}\)|[0-9]{1,4})$/;
  if (text.match(badge)?.[1] === aria) return aria;
  if (aria.match(badge)?.[1] === text) return text;
  return '';
};
const tabOutside = 'article,[role="article"],aside,form,dialog,[role="dialog"],[role="menu"],' +
  '[role="tabpanel"],[role="complementary"],[role="search"],[data-testid="sidebarColumn"],' +
  '[data-testid="placementTracking"],[aria-modal="true"],[contenteditable],blockquote';
const tabBar = '[role="tablist"],nav,[role="navigation"],header,[role="banner"]';
const detachedHeader = (column, tabs) => {
  if (location.pathname !== '/home' || location.search || location.hash) return false;
  const bar = tabs[0].bar;
  const region = bar.closest('main,[role="main"]');
  if (region && region !== column.closest('main,[role="main"]')) return false;
  if (bar.contains(column) || bar.closest('[data-testid="primaryColumn"]')) return false;
  const first = Array.from(column.querySelectorAll(articleSelector)).find(el => visible(el) && topLevelPost(el));
  if (!first) return false;
  const row = first.getBoundingClientRect();
  const [a,b] = tabs.map(t => t.node.getBoundingClientRect());
  // Only the switcher directly over this feed can qualify. Ignore drawers,
  // side panels, and navigation from any other timeline.
  if (!row.width || !a.width || !b.width || !a.height || !b.height ||
      Math.max(a.top,b.top) >= Math.min(a.bottom,b.bottom) ||
      Math.max(a.top,b.top) > 180 || Math.min(a.right,b.right) > Math.max(a.left,b.left) + 2) return false;
  if (![a,b].every(r => r.left + r.width/2 >= row.left && r.left + r.width/2 <= row.right)) return false;
  return !!(bar.compareDocumentPosition(first) & Node.DOCUMENT_POSITION_FOLLOWING) ||
    Math.max(a.bottom,b.bottom) <= row.top + 2;
};
const pairedTabs = candidates => {
  if (candidates.length !== 2 || candidates[0].bar !== candidates[1].bar ||
      candidates[0].name === candidates[1].name || candidates[0].active === candidates[1].active) return null;
  return candidates;
};
// The active tab must be positively selected. An unselected tab may
// omit aria-selected. A malformed or duplicate selection cannot qualify.
const homeTabs = (column, shownTab = visible) => {
  const local = [], detached = [];
  for (const node of document.querySelectorAll('[role="tab"]')) {
    if (!shownTab(node) || node.closest(tabOutside)) continue;
    const bar = node.closest(tabBar);
    if (!bar) continue;
    const inside = column.contains(bar);
    const name = tabName(node);
    const value = node.getAttribute('aria-selected');
    if (name !== 'for you' && name !== 'following') {
      if (inside && value === 'true') return [];
      continue;
    }
    if (value !== null && value !== 'true' && value !== 'false') return [];
    (inside ? local : detached).push({node,bar,name,active:value === 'true'});
  }
  if (local.length) return local;
  if (!pairedTabs(detached) || !detachedHeader(column,detached)) return [];
  if (Array.from(detached[0].bar.querySelectorAll('[role="tab"][aria-selected="true"]'))
      .some(node => shownTab(node) && !detached.some(t => t.node === node))) return [];
  return detached;
};
const homePair = (column, shownTab = visible) => pairedTabs(homeTabs(column, shownTab));
// Only a timeline read may use a lone selected tab during hydration.
const readHomeTab = (column, shownTab) => {
  const tabs = homeTabs(column, shownTab);
  if (tabs.length === 1) return tabs[0].active ? tabs[0] : null;
  return pairedTabs(tabs)?.find(t => t.active);
};
const homeChange = Symbol.for('dev.zitter.home-selection');
