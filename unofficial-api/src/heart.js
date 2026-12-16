// A toggle can retain the name “Like” while aria-pressed changes. X also
// renders commands whose name changes from “Like” to “Liked” or “Unlike”.
// Use one interpretation for the feed, the press and the read-back.
const heartState = button => {
  const test = button.getAttribute('data-testid');
  const text = (button.getAttribute('aria-label') || '').trim();
  const action = text.match(/(?:^|[.,] +)(Like|Unlike|Liked|Remove like|Undo like)[.!]?$/i);
  const marker = test === 'like' || test === 'unlike';
  const pressed = button.getAttribute('aria-pressed');
  if (test && !marker) return null;
  if (!marker && !action) return null;
  if (pressed !== null && pressed !== 'true' && pressed !== 'false') return 'conflict';
  const namedOn = action && action[1].toLowerCase() !== 'like';
  if (marker) {
    const on = test === 'unlike';
    if (pressed !== null && on !== (pressed === 'true')) return 'conflict';
    if (namedOn && !on) return 'conflict';
    return on;
  }
  if (namedOn && pressed === 'false') return 'conflict';
  return pressed === 'true' || !!namedOn;
};
