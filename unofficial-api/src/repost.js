// A toggle can retain its accessible name even after state changes.
const repostState = button => {
  const test = button.getAttribute('data-testid');
  const text = (button.getAttribute('aria-label') || '').trim();
  const action = text.match(/(?:^|[.,] +)(Repost|Undo repost|Reposted|Remove repost|Retweet|Undo retweet|Retweeted)[.!]?$/i);
  if (test && test !== 'retweet' && test !== 'unretweet') return null;
  if (!test && !action) return null;
  const pressed = button.getAttribute('aria-pressed');
  if (pressed !== null && pressed !== 'true' && pressed !== 'false') return 'conflict';
  const namedOn = action && !/^(repost|retweet)$/i.test(action[1]);
  if (test) {
    const on = test === 'unretweet';
    if (pressed !== null && on !== (pressed === 'true') || namedOn && !on) return 'conflict';
    return on;
  }
  if (namedOn && pressed === 'false') return 'conflict';
  return pressed === 'true' || !!namedOn;
};
