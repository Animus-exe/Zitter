// This observer is shared by the profile header and the native review.
// A bare Follow button in suggestions never identifies a profile.
const profileControl = (column, title, target, shown, following, followers) => {
  const before = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
  // Some profiles place Message and Follow after both connection counts.
  // Only the row above the profile tabs can extend the header. Never expand
  // the search through posts, recommendations or the rest of the page.
  const tabs = following && followers && before(title, following) && before(title, followers) &&
    Array.from(column.querySelectorAll('[role="tablist"]')).find(el =>
      before(following, el) && before(followers, el) && shown(el) && el.querySelector('[role="tab"]'));
  const lock = '[data-testid="icon-lock"],[data-testid="icon-protected"],[aria-label="Protected account" i],[aria-label="Protected posts" i],[aria-label="Protected tweets" i]';
  const protectedProfile = !!title.querySelector(lock) || !!(tabs &&
    Array.from(column.querySelectorAll(lock)).some(el => before(title, el) && before(el, tabs)));
  const meaning = s => {
    if (/^follow$/i.test(s)) return 'available';
    if (/^(?:following|unfollow)$/i.test(s)) return 'following';
    if (/^(?:requested|pending|cancel follow request)$/i.test(s)) return 'requested';
    return null;
  };
  const found = [];
  for (const node of column.querySelectorAll('button,[role="button"]')) {
    if (!shown(node) || node.closest('a[href],nav,aside,form,[role="menu"],[role="listitem"],[role="complementary"],[role="region"],[role="feed"],[role="tablist"],[data-testid="cellInnerDiv"],[data-testid="UserDescription"]')) continue;
    if (!before(node, title) && !(tabs && before(following, node) && before(followers, node) &&
        before(node, tabs) && !node.contains(tabs))) continue;
    const aria = (node.getAttribute('aria-label') || '').trim();
    const named = aria.match(/^(Follow|Following|Unfollow|Requested|Pending|Cancel follow request) @([a-z0-9_]{1,15})$/i);
    const marker = node.getAttribute('data-testid') || '';
    const test = marker.match(/^([1-9][0-9]{0,19})-(follow|unfollow|cancelFollowRequest)$/i);
    if (!named && !test) continue;
    if (!named || named[2].toLowerCase() !== target || (marker && !test)) return null;
    const state = meaning(named[1]);
    const text = (node.innerText || '').trim();
    if (!state || meaning(text) !== state) return null;
    if (test) {
      const indicated = test[2].toLowerCase() === 'cancelfollowrequest' ? 'requested' : meaning(test[2]);
      if (indicated !== state) return null;
    }
    const pressed = node.getAttribute('aria-pressed');
    if (pressed !== null && pressed !== String(state === 'following')) return null;
    found.push({node, relation:{state, protected:protectedProfile, id:test ? test[1] : null}});
  }
  return found.length === 1 ? found[0] : null;
};
