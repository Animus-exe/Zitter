// Accept only the bookmark control for a verified post. A bare number,
// a folder picker or an unrelated saved item is not an action.
const bookmarkState = button => {
  const marker = button.getAttribute('data-testid');
  const text = (button.getAttribute('aria-label') || '').trim();
  const label = text.match(/(?:^|[.,] +)(Bookmark|Bookmarked|Remove Bookmark|Remove from Bookmarks|Undo Bookmark)[.!]?$/i);
  if (marker && !['bookmark','removeBookmark'].includes(marker)) return null;
  if (!marker && !label) return null;
  const pressed = button.getAttribute('aria-pressed');
  if (pressed !== null && pressed !== 'true' && pressed !== 'false') return 'conflict';
  const remove = label && label[1].toLowerCase() !== 'bookmark';
  if (marker) {
    const value = marker === 'removeBookmark';
    if ((pressed !== null && (pressed === 'true') !== value) || (remove && !value)) return 'conflict';
    return value;
  }
  if (remove && pressed === 'false') return 'conflict';
  return pressed === 'true' || !!remove;
};
