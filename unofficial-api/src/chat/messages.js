  const entries = shown(log, entrySelector).filter(el =>
    !el.closest(excluded) && !shown(el, entrySelector).length).slice(-32);
  const content = root => {
    let result = '';
    const visit = (node, depth) => {
      if (depth > 18 || result.length > 4096) return;
      if (node.nodeType === Node.TEXT_NODE) {
        result += node.nodeValue.slice(0, 4097);
      } else if (node.nodeName === 'BR' && !node.closest('[hidden],[aria-hidden="true"]')) {
        result += '\n';
      } else if (node.nodeType === Node.ELEMENT_NODE &&
                 !node.matches(excluded + ',time') && visible(node) &&
                 (node === root || !node.matches('[data-testid="messageSender"],[data-message-sender]'))) {
        if (node.tagName === 'IMG') result += inlineEmoji(node);
        for (const child of node.childNodes) visit(child, depth + 1);
        if (node.matches('div,p')) result += '\n';
      }
    };
    visit(root, 0);
    const characters = Array.from(result.trim());
    return characters.length > 2048 ? characters.slice(0, 2047).join('') + '…' : result.trim();
  };
  const rows = [];
  const seen = new Set();
  for (const entry of entries) {
    const key = entry.getAttribute('data-message-id');
    if (key && seen.has(key)) continue;
    const eligible = selector => shown(entry, selector).filter(el => !el.closest(excluded));
    const bodies = eligible('[data-testid="messageText"]');
    if (!bodies.length) bodies.push(...eligible('div[lang],p[lang],span[lang]'));
    if (!bodies.length) bodies.push(...eligible('p'));
    const parts = bodies.filter(el => !el.closest('time,[data-testid="messageSender"],[data-message-sender]') &&
      !bodies.some(other => other !== el && other.contains(el)));
    const text = parts.map(content).filter(Boolean).join('\n');
    if (!text || Array.from(text).length > 2048) continue;
    const byline = eligible('[data-testid="messageSender"],[data-message-sender]')
      .find(el => !parts.some(body => body.contains(el)));
    const sender = byline ? Array.from(content(byline).replace(/\s+/g, ' ')).slice(0, 96).join('') : '';
    const mine = entry.matches('[data-direction="outgoing"],[data-is-own="true"]');
    const datetime = eligible('time[datetime]')[0]?.dateTime;
    const time = datetime && Number.isFinite(Date.parse(datetime)) ? new Date(datetime).toISOString() : null;
    rows.push({text, sender, mine, time});
    if (key) seen.add(key);
  }
  const empty = !rows.length && !entries.length && shown(log, '[role="status"],h2,[role="heading"]')
    .some(el => !el.closest(excluded) && /^no messages(?: yet)?[.!]?$/i.test(el.innerText.trim()));
  if (!rows.length && !empty) return 'null';
  return JSON.stringify({path, handle, rows, empty});
