  if (!videos.length) {
    // A missing player can hydrate lazily on the status page. A read-only
    // probe never presses the fallback Play control, even while waiting.
    const buttons = findAll(row, 'button,[role="button"]').filter(node => {
      if (!own(node) || !enabled(node) || node.closest('form,a[href]')) return false;
      const label = (node.getAttribute('aria-label') || node.getAttribute('title') || node.innerText || '').trim();
      return /^play (?:this )?video$/i.test(label) ||
        (row.contains(node.closest(player)) && (/^play$/i.test(label) ||
          (!label && node.matches('[data-testid="playButton"]'))));
    });
    if (buttons.length > 1) return 'ambiguous';
    if (exact && page[1].toLowerCase() === request.author.toLowerCase() &&
        !location.search && !location.hash) {
      __ACTIVATE__
    }
    return exact || buttons.length || findAll(row,player).some(own) ? 'pending' : 'missing';
  }
  const video = videos[0];
  const source = video.currentSrc || video.src;
  if (!source) return 'pending';
  if (/^blob:https:\/\/x\.com\/[a-zA-Z0-9_-]{1,128}$/.test(source)) {
    if (typeof WeakRef !== 'function') return 'missing';
    // Keep only a fingerprint to detect a swapped player source without
    // retaining or returning the transient object URL.
    let hash = 14695981039346656037n;
    for (let i = 0; i < source.length; i++)
      hash = BigInt.asUintN(64, (hash ^ BigInt(source.charCodeAt(i))) * 1099511628211n);
    globalThis[Symbol.for('dev.zitter.selectedVideo')] = {
      video: new WeakRef(video), row: new WeakRef(row), id: request.id, sourceHash: hash.toString(16)
    };
    return 'blob';
  }
  // Mirror playback::trusted_url here so even untrusted strings never
  // cross the isolated-world boundary. The Rust caller checks again.
  if (source.length > 4096 || !source.startsWith('https://video.twimg.com/')) return 'missing';
  let url;
  try { url = new URL(source); } catch { return 'missing'; }
  if (url.href !== source || source.includes('#') || !/\.(?:mp4|m3u8)$/i.test(url.pathname)) return 'missing';
  if (!url.pathname.slice(1).split('/').every(part =>
      part.split('.').every(word => /^[a-zA-Z0-9_~-]+$/.test(word)))) return 'missing';
  if (source.includes('?') && !url.search.slice(1).split('&').every(part =>
      /^[a-zA-Z0-9_~-]+=[a-zA-Z0-9_~.+,=-]+$/.test(part))) return 'missing';
  return source;
