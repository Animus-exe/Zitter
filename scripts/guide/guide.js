'use strict';
const $ = selector => document.querySelector(selector);
const menu = $('#menu');
function setMenu(open) {
  document.body.classList.toggle('open', open);
  menu.setAttribute('aria-expanded', String(open));
  menu.setAttribute('aria-label', open ? 'Close navigation' : 'Open navigation');
}
menu.onclick = () => setMenu(!document.body.classList.contains('open'));
document.addEventListener('click', e => {
  if (!e.target.closest('#menu,#nav') || e.target.closest('#nav a')) setMenu(false);
});

const toc = [...document.querySelectorAll('#toc a')];
function track() {
  const active = toc.filter(link => document.getElementById(link.hash.slice(1))?.getBoundingClientRect().top < 124);
  const atEnd = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2;
  const section = atEnd ? toc.at(-1) : active.at(-1) || toc[0];
  for (const link of toc) {
    if (link === section) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  }
}
window.addEventListener('scroll', track, { passive: true });
track();

for (const button of document.querySelectorAll('.copy')) {
  const label = button.innerHTML;
  button.onclick = async () => {
    const code = button.closest('.snippet').querySelector('code');
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied';
    } catch {
      // Local files can lack clipboard permission. Keep the text selected for manual copying.
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = document.execCommand('copy') ? 'Copied' : 'Text selected';
    }
    setTimeout(() => { button.innerHTML = label; }, 1800);
  };
}

const search = $('#search'), dialog = $('dialog'), input = $('dialog input'), results = $('#results');
if (!/Mac|iPhone|iPad/.test(navigator.platform)) $('kbd').textContent = 'Ctrl K';
let selected;
function select(index) {
  const all = [...results.querySelectorAll('a')];
  if (!all.length) return;
  selected = (index + all.length) % all.length;
  for (const [i, item] of all.entries()) item.classList.toggle('selected', i === selected);
  all[selected].scrollIntoView({ block: 'nearest' });
}
function showResults() {
  const words = input.value.trim().toLowerCase().split(/\s+/);
  const matches = window.guideIndex.map(page => {
    const title = page.name.toLowerCase();
    const rank = word => title.includes(word) ? 3 : page.group.toLowerCase().includes(word) ? 2 : page.body.includes(word) ? 1 : 0;
    const scores = words.map(rank);
    const score = !words[0] ? Number(!page.url.includes('#')) : scores.every(Boolean) ? scores.reduce((a,b) => a+b) : 0;
    return {page, score};
  }).filter(m => m.score).sort((a,b) => b.score - a.score);
  results.replaceChildren();
  if (!matches.length) {
    const empty = document.createElement('p');
    empty.textContent = 'No matching sections. Try a different term.';
    results.append(empty);
  }
  for (const {page} of matches) {
    const a = document.createElement('a'), label = document.createElement('small');
    a.href = page.url;
    label.textContent = page.group;
    a.append(label, page.name);
    a.onclick = () => dialog.close();
    results.append(a);
  }
  select(0);
}
search.onclick = () => {
  setMenu(false);
  dialog.showModal();
  input.value = '';
  showResults();
  input.focus();
};
input.oninput = showResults;
$('.query button').onclick = () => dialog.close();
dialog.onclick = e => { if (e.target === dialog) dialog.close(); };
document.addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    setMenu(false);
    if (dialog.open) dialog.close();
  } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' || !dialog.open && e.key === '/') {
    e.preventDefault();
    if (!dialog.open) search.click();
  } else if (e.target === input) {
    if (e.key === 'Enter') results.querySelector('.selected')?.click();
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      select(selected + (e.key === 'ArrowDown' ? 1 : -1));
    }
  }
});

function highlightSource() {
  for (const line of document.querySelectorAll('.line.focus')) line.classList.remove('focus');
  const range = /^#L(\d+)(?:-L(\d+))?$/.exec(location.hash);
  if (!range) return;
  const first = Number(range[1]), last = Number(range[2] || first);
  const start = document.getElementById('L' + first);
  if (!start || !document.getElementById('L' + last) || first > last) return;
  for (let n = first; n <= last; n++) document.getElementById('L' + n).classList.add('focus');
  start.scrollIntoView({block: 'start', inline: 'nearest'});
}
if (document.body.classList.contains('source')) {
  window.addEventListener('hashchange', highlightSource);
  window.addEventListener('load', highlightSource);
}
