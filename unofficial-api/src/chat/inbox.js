  const seen = new Set();
  const rows = [];
  for (const el of cards) {
    const route = cardPath(el);
    const id = conversationId(route);
    if (seen.has(id)) continue;
    const lines = linesFor(el);
    if (!lines.length) continue;
    const name = Array.from(lines.shift()).slice(0, 96).join('');
    const preview = Array.from(lines.join(' ')).slice(0, 420).join('');
    const datetime = shown(el, 'time[datetime]')[0]?.dateTime;
    const time = datetime && Number.isFinite(Date.parse(datetime)) ? new Date(datetime).toISOString() : null;
    const unread = [el,...el.querySelectorAll('[aria-label],[data-testid*="unread" i],[data-unread]')].some(node =>
      visible(node) && (/^(?:[1-9]\d*\+? )?(?:unread|unread messages?|new messages?)$/i.test(node.getAttribute('aria-label') || '') ||
        node.matches('[data-testid*="unread" i],[data-unread="true"]')));
    rows.push({name, preview, time, unread, route});
    seen.add(id);
    if (rows.length >= 32) break;
  }
  const empty = !rows.length && headings.some(el =>
    /^(?:no (?:messages|conversations|chats)(?: yet)?|welcome to your inbox)[.!]?$/i.test(el.innerText.trim()));
  if (!rows.length && !empty) return 'null';
  return JSON.stringify({path, handle, rows, empty});
