// Use the browser's line breaks for ordinary text. When a line contains
// inline emoji, reconstruct only its rendered text and line boundaries.
const richText = (root, limit = 128) => {
  if (!root || root.closest('[hidden],[inert],[aria-hidden="true"]')) return '';
  if (!root.querySelector('img[alt]')) return Array.from((root.innerText || '').trim()).slice(0,limit).join('');
  let text = '';
  const visit = (node, depth) => {
    if (depth > 24 || text.length > limit * 3) return;
    if (node.nodeType === Node.TEXT_NODE) {
      text += node.nodeValue.slice(0, limit * 3);
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE ||
        node.matches('script,style,svg,input,textarea,select,[hidden],[inert],[aria-hidden="true"]') ||
        node !== root && node.matches('button,[role="button"]')) return;
    if (node.tagName === 'IMG') {
      text += inlineEmoji(node);
      return;
    }
    const style = getComputedStyle(node);
    if (style.display === 'none' || style.visibility !== 'visible' || style.opacity === '0') return;
    const block = node !== root && node.matches('div,p,li') && !style.display.startsWith('inline');
    if (node.tagName === 'BR' || block && text && !text.endsWith('\n')) text += '\n';
    for (const child of node.childNodes) visit(child, depth + 1);
    if (block && !text.endsWith('\n')) text += '\n';
  };
  visit(root, 0);
  return Array.from(text.trim()).slice(0,limit).join('');
};
