  // The location can switch before the old messages disappear. Require
  // independent evidence for the pane before reading any message text.
  const excluded = 'aside,nav,blockquote,[role="menu"],[role="tooltip"],[role="dialog"],' +
    'form,[contenteditable]:not([contenteditable="false"]),[role="textbox"],textarea,input,select,' +
    '[role="button"],button,script,style,svg,[data-testid="quotedMessage"]';
  const panes = shown(main, logSelector).filter(el => !el.closest(excluded) &&
    !el.querySelector(cardMarker) && !shown(el, logSelector).length);
  if (panes.length !== 1) return 'null';
  const log = panes[0];
  if (log.closest('[aria-busy="true"]') || shown(log, '[role="progressbar"]').length) return 'null';
  const id = conversationId(path);
  const active = cards.filter(a => a.closest(activeCard));
  if (active.length > 1 || active.some(a => conversationId(cardPath(a)) !== id)) return 'changed';
  const markers = shown(log, '[data-conversation-id]');
  for (let el = log; el && main.contains(el); el = el.parentElement) {
    if (el.hasAttribute('data-conversation-id')) markers.push(el);
  }
  if (markers.some(el => el.dataset.conversationId !== id)) return 'changed';
  if (!markers.length) {
    // For semantic layouts bind a unique title outside the transcript to a
    // unique inbox entry. An active link on its own can still be stale.
    const selected = cards.filter(a => conversationId(cardPath(a)) === id);
    if (selected.length !== 1) return 'null';
    const name = linesFor(selected[0])[0];
    const titles = headings.filter(el => !el.closest(logSelector) && !el.matches('[role="status"]'));
    if (!name || cards.some(a => a !== selected[0] && linesFor(a)[0] === name) ||
        titles.filter(el => richText(el, 97) === name).length !== 1) return 'null';
  }

  const entrySelector = '[data-testid="messageEntry"],[data-message-id],[role="listitem"],li,article,[role="article"]';
