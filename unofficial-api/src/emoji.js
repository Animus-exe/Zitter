// X replaces some text runs with Twemoji images. An alt label is not
// ordinary post text. Accept one visible emoji, never captions or avatars.
const inlineEmoji = image => {
  const value = image.alt;
  if (!value || value.length > 48 ||
      !/^(?:\p{Regional_Indicator}{2}|[0-9#*]\uFE0F?\u20E3|\u{1F3F4}[\u{E0061}-\u{E007A}]{5,8}\u{E007F}|\p{Extended_Pictographic}\uFE0F?\p{Emoji_Modifier}?(?:\u200D\p{Extended_Pictographic}\uFE0F?\p{Emoji_Modifier}?)*)$/u.test(value) ||
      !visible(image) || image.closest('[data-testid^="UserAvatar"],[data-testid="Tweet-User-Avatar"],[data-testid="tweetPhoto"]')) return '';
  // An image with no source can display its fallback text directly. For
  // an actual asset, the CDN path must also identify this exact sequence.
  const src = image.currentSrc || image.src;
  if (src) {
    const match = src.match(/^https:\/\/abs(?:-\d+)?\.twimg\.com\/emoji\/v\d+\/(?:svg|72x72)\/([a-f0-9-]+)\.(?:svg|png)$/);
    if (!match) return '';
    const points = Array.from(value, c => c.codePointAt(0).toString(16));
    if (match[1] !== points.join('-') && match[1] !== points.filter(p => p !== 'fe0f').join('-')) return '';
  } else if (image.srcset) return '';
  const r = image.getBoundingClientRect();
  let left = Math.max(0, r.left), right = Math.min(innerWidth, r.right);
  let top = Math.max(0, r.top), bottom = Math.min(innerHeight, r.bottom);
  for (let p = image.parentElement; p; p = p.parentElement) {
    const s = getComputedStyle(p);
    if (s.opacity === '0' || s.display === 'none' || s.visibility !== 'visible') return '';
    if (s.overflowX === 'visible' && s.overflowY === 'visible') continue;
    const box = p.getBoundingClientRect();
    if (s.overflowX !== 'visible') {
      left = Math.max(left, box.left);
      right = Math.min(right, box.right);
    }
    if (s.overflowY !== 'visible') {
      top = Math.max(top, box.top);
      bottom = Math.min(bottom, box.bottom);
    }
  }
  return left < right && top < bottom ? value : '';
};
