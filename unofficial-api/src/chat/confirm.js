// An empty composer, a toast or a matching old body cannot prove delivery.
const fresh = state.history.filter(row => row.mine && !previous.ids.has(row.key));
if (fresh.length !== 1) return 'pending';
const {entry, key: messageId} = fresh[0];
if (previous.entries.has(entry) || BigInt(messageId) <= previous.highest ||
    Array.from(state.log.querySelectorAll('[data-message-id]')).filter(el =>
      el.dataset.messageId === messageId).length !== 1) return 'pending';
const bodies = state.shown(entry,'[data-testid="messageText"],div[lang],p,span[lang]')
  .filter(el => !el.closest('time,[data-message-sender],[data-testid="messageSender"],[role="status"],blockquote'));
const plain = bodies.filter(el => !bodies.some(other => el !== other && other.contains(el)));
if (plain.length !== 1 ||
    plain[0].querySelector('[hidden],[aria-hidden="true"],[contenteditable],button,script,style') ||
    Array.from(entry.querySelectorAll('img')).some(img => !plain[0].contains(img) &&
      !img.src.startsWith('https://pbs.twimg.com/profile_images/')) ||
    entry.querySelector('video,audio,canvas,iframe,[data-testid*="attachment" i],[data-testid="quotedMessage"],blockquote')) return 'pending';
// innerText omits Twemoji. Preserve the exact order and whitespace of the
// draft, and only accept an image that proves its visible emoji sequence.
// Verify the non-image run against WebKit so an invisible suffix, collapsed
// space or unexpected line break cannot silently change the match.
if (!plain[0].querySelector('img')) {
  if (plain[0].innerText !== text) return 'pending';
} else {
  let rendered = '', withoutImages = '';
  const visit = (node, depth) => {
    if (depth > 24 || rendered.length > text.length) return false;
    if (node.nodeType === Node.TEXT_NODE || node.nodeName === 'BR') {
      const piece = node.nodeName === 'BR' ? '\n' : node.nodeValue;
      rendered += piece;
      withoutImages += piece;
      return true;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return false;
    if (node.tagName === 'IMG') {
      const emoji = state.inlineEmoji(node);
      if (!emoji) return false;
      rendered += emoji;
      return true;
    }
    return node.matches('span,a,strong,b,i,em') &&
      Array.from(node.childNodes).every(child => visit(child, depth + 1));
  };
  if (!Array.from(plain[0].childNodes).every(child => visit(child, 0)) ||
      rendered !== text || withoutImages !== plain[0].innerText) return 'pending';
}
const times = state.shown(entry,'time[datetime]');
if (times.length !== 1 || plain[0].contains(times[0])) return 'pending';
const timestamp = times[0].dateTime;
const parts = timestamp.match(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(?:Z|[+-]\d{2}:?\d{2})$/i);
const sent = Date.parse(timestamp);
if (!parts || !Number.isFinite(sent) || sent > Date.now() + 1000) return 'pending';
// Some time elements only identify a whole second. Allow that exact
// second, but never round a timestamp with an explicit fractional part.
if (sent < previous.started &&
    (parts[1] || sent !== Math.floor(previous.started / 1000) * 1000)) return 'pending';
delete globalThis[key];
return 'confirmed';
