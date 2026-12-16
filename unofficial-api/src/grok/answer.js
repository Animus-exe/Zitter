// Nothing from an existing thread qualifies. Anchor to one exact, newly
// rendered user question. Exclude navigation, history and suggested prompts.
const fresh = el => !state.before.has(el) && inChat(el) &&
  !el.closest('form,[contenteditable],textarea,button,[role="button"],[role="dialog"],[data-testid="tweet"],[role="menuitem"]');
const after = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
const messages = all(root, userRole).filter(fresh);
if (messages.length > 1) return 'ambiguous';
const exact = el => el.innerText.trim() === prompt.trim();
let question = messages[0];
if (question && !exact(question) && !all(question, 'p,div,span').some(exact)) return 'pending';
if (!question) {
  const matches = all(root, 'p,div,span,[role="listitem"]').filter(el =>
    fresh(el) && !el.closest(assistantRole) && !el.closest('a,aside,blockquote') && exact(el));
  const outer = matches.filter(el => !matches.some(parent => el !== parent && parent.contains(el)));
  if (outer.length !== 1) return outer.length ? 'ambiguous' : 'pending';
  question = outer[0];
}
const following = el => fresh(el) && after(question, el) && !question.contains(el) &&
  !el.closest('a,blockquote,' + userRole);
let answers = all(root, assistantRole).filter(following);
if (!answers.length) {
  answers = all(root,'[data-testid="markdown"],[class~="markdown"],[class~="prose"]').filter(following);
}
if (!answers.length) {
  // Some layouts expose a Copy response control rather than author metadata.
  for (const control of all(root, 'button[aria-label],[role="button"][aria-label]')) {
    if (state.before.has(control) || !inChat(control) || !after(question,control) ||
        !/^copy (?:response|answer)$/i.test(control.getAttribute('aria-label').trim())) continue;
    const el = control.closest('article,[role="article"],[role="listitem"]');
    if (el && following(el)) answers.push(el);
  }
}
answers = answers.filter(el => !answers.some(parent => el !== parent && parent.contains(el)));
if (answers.length !== 1) return answers.length ? 'ambiguous' : 'pending';
const answer = answers[0];
if (answer.querySelector(userRole)) return 'ambiguous';
const skip = excluded + ',button,[role="button"],svg,input,select,textarea,form,details,[role="status"],[role="progressbar"],[aria-label="Grok"],[data-testid*="thinking" i],[data-testid="tweet"],[data-testid*="reasoning" i],script,style';
let body = '';
const visit = (node,depth) => {
  if (body.length > 32000 || depth > 48) return;
  if (node.nodeType === Node.TEXT_NODE) {
    body += node.nodeValue.slice(0,32001);
    return;
  }
  if (node.nodeType !== Node.ELEMENT_NODE || node.matches(skip) || !visible(node)) return;
  if (node.tagName === 'IMG') body += inlineEmoji(node);
  if (node.tagName === 'BR') body += '\n';
  for (const child of node.childNodes) visit(child, depth+1);
  if (node.matches('p,li,pre,h1,h2,h3,h4,h5,h6,div,tr') && !body.endsWith('\n')) body += '\n';
};
visit(answer,0);
body = body.trim();
if (!body) return 'pending';
if (body.length > 32000) body = Array.from(body).slice(0,31990).join('') + '\n…';
const busy = all(root,'[aria-busy="true"],[role="progressbar"],[aria-label^="Stop generating" i],[aria-label="Stop" i],[aria-label^="Stop response" i]').some(inChat);
return (busy ? 'stream:' : 'answer:') + body;
