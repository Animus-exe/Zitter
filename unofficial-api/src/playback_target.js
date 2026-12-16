  const path = location.pathname;
  const page = path.match(/^\/([a-zA-Z0-9_]{1,15})(?:\/status\/([1-9]\d{0,19}))?$/);
  const thread = !!page?.[2];
  const exact = thread && page[2] === request.id &&
    (page[1] === 'i' || page[1].toLowerCase() === request.author.toLowerCase());
  if (path !== '/home' && path !== '/i/bookmarks' &&
      (!page || (reservedRoute.test(page[1]) && !(thread && page[1] === 'i')))) return 'missing';
  if (main.length > 1 || dialogs.length > 1) return 'ambiguous';
  if (!main.length) return exact ? 'pending' : 'missing';
  // Start verifies uniqueness across the feed. A frame can only read that
  // exact node, never reacquire a post that has been unmounted or recycled.
  const rows = request.command === 'frame'
    ? onPost(request, globalThis[Symbol.for('dev.zitter.selectedVideo')]?.row?.deref() ?? null)
    : onPost(request);
  if (!rows.length) {
    const hydrating = exact && findAll(main[0], '[role="progressbar"],[aria-busy="true"]').length;
    return hydrating ? 'pending' : 'missing';
  }
  if (rows.length !== 1) return 'ambiguous';
  const {row, meta} = rows[0];
  if (dialogs.length && (!exact || !dialogs[0].contains(row))) return 'missing';
  if (!visible(meta.by)) return 'missing';
  // A genuine permalink can be an empty overlay anchor with no own box.
  // postByline validates its row and status ID. Reject concealed anchors
  // without requiring the timestamp itself to occupy any pixels.
  for (let el = meta.link || meta.time; el && el !== row; el = el.parentElement) {
    const css = getComputedStyle(el);
    if (css.display === 'none' || css.visibility !== 'visible' || css.opacity === '0') return 'missing';
  }
  const player = '[data-testid="videoPlayer"],[data-testid="videoComponent"],[data-testid="videoPlayerContainer"],' +
    '[aria-label="Video player" i],[aria-label="Video" i],[aria-roledescription="video" i]';
  const own = node => {
    if (!meta.own(node) || meta.content?.contains(node) ||
        row.contains(node.closest('form,[contenteditable="true"],[role="menu"],[data-testid="tweetText"]'))) return false;
    // Exclude links to another post, cards and unlabelled quote wrappers.
    for (let p = node.parentElement; p && p !== row; p = p.parentElement) {
      if (p.matches('a[href]')) {
        if (p.origin !== location.origin || p.username || p.password ||
            !p.pathname.toLowerCase().startsWith('/' + request.author.toLowerCase() + '/status/' + request.id + '/video/')) return false;
      } else if (p.matches('[role="link"]') && p.querySelector('a[href*="/status/"]')) return false;
    }
    return true;
  };
  const videos = findAll(row, 'video').filter(own);
  if (videos.length > 1) return 'ambiguous';
