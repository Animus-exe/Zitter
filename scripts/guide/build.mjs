import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync,
  realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, extname, join, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked, Renderer } from 'marked';
import hljs from 'highlight.js';

const root = fileURLToPath(new URL('../../', import.meta.url));
process.chdir(root);
const out = resolve('dist/api-docs');
const cargo = resolve(process.env.CARGO_TARGET_DIR || 'target');
mkdirSync(dirname(out), { recursive: true });
const stage = mkdtempSync(out + '.build-');
const read = path => readFileSync(path, 'utf8');
const escape = text => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;')
  .replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const version = read('unofficial-api/Cargo.toml').match(/^version = "([^"]+)"/m)[1];
const ref = 'reference/zitter_api/index.html';
const pages = [
  ['unofficial-api/README.md', 'index', 'Overview'],
  ['unofficial-api/docs/public-reads.md', 'public-reads', 'Public feeds'],
  ['unofficial-api/docs/snapshots.md', 'snapshots', 'Timeline snapshots'],
  ['unofficial-api/docs/account-integration.md', 'account-integration', 'Account integration'],
  ['unofficial-api/docs/publishing.md', 'publishing', 'Official publishing'],
  ['README.md', 'project', 'Zitter'],
  ['docs/engineering.md', 'engineering', 'Engineering notes'],
  ['docs/connecting-x.md', 'account', 'Account guide'],
  ['CONTRIBUTING.md', 'contributing', 'Contributing'],
  ['docs/artwork.md', 'artwork', 'Artwork credits']
].map(([src, file, title]) => ({ src, file: file + '.html', title, toc: [] }));
const api = pages.slice(0, 5);
const search = [], sources = new Map();
const input = path => {
  if (!lstatSync(path).isFile() || realpathSync(path) !== resolve(path))
    throw new Error('Expected a regular, local file at ' + path);
  return path;
};
function copy(src, dest) {
  mkdirSync(dirname(join(stage, dest)), { recursive: true });
  copyFileSync(input(src), join(stage, dest));
}
const save = (dest, text) => writeFileSync(join(stage, dest), text);
const pathMap = {
  desktop: 'desktop/src/main.rs', scripts: 'scripts/package-mac.sh',
  'scripts/guide': 'scripts/guide/build.mjs', docs: 'docs/connecting-x.md',
  'desktop/assets': 'docs/artwork.md', 'unofficial-api': 'unofficial-api/README.md',
  'unofficial-api/docs': 'unofficial-api/README.md', 'unofficial-api/src': 'unofficial-api/src/lib.rs',
  'desktop/src': 'desktop/src/main.rs', 'docs/brand': 'docs/brand/z.svg',
};
function link(src, href) {
  if (/^https:\/\//.test(href) || href.startsWith('#')) return href;
  const [raw, anchor] = href.split('#');
  let path = posix.normalize(posix.join(posix.dirname(src), raw)).replace(/\/$/, '');
  path = Object.hasOwn(pathMap, path) ? pathMap[path] : path;
  const suffix = anchor ? '#' + anchor : '';
  const page = pages.find(p => p.src === path);
  if (page) return page.file + suffix;
  if (!anchor && /^unofficial-api\/src\/[\w/]+\.rs$/.test(path))
    return path.replace('unofficial-api/src/', 'reference/src/zitter_api/') + '.html' + suffix;
  if (/^(docs\/(brand\/)?[\w-]+\.(png|svg|jpg)|desktop\/assets\/[\w-]+\.jpg)$/.test(path)) {
    copy(path, 'assets/' + path);
    return 'assets/' + path;
  }
  if (!/^((desktop|unofficial-api)\/(src|examples)\/[\w/]+\.rs|((desktop|unofficial-api)\/)?Cargo\.toml|LICENSE|desktop\/assets\/\w+-LICENSE.txt|\.github\/workflows\/ci.yml|scripts\/(package-mac\.sh|measure-mac\.py|guide\/build\.mjs))$/.test(path))
    throw new Error('Unsupported local link in ' + src + ' to ' + href);
  const file = 'source-' + path.replaceAll('/', '-') + '.html';
  if (!sources.has(path)) sources.set(path, {file, ranges: new Set()});
  if (anchor) sources.get(path).ranges.add(anchor);
  return file + suffix;
}

// Carry multiline highlight.js spans across line boundaries. The empty
// gutter anchors use CSS labels so the copied source contains no line numbers.
function sourceLines(html, ranges) {
  const lines = html.split('\n');
  const starts = new Map(), spans = [];
  for (const range of ranges) {
    const match = /^L(\d+)(?:-L(\d+))?$/.exec(range);
    const first = Number(match?.[1]), last = Number(match?.[2] || first);
    if (!first || first > last || last > lines.length - Number(!lines.at(-1)))
      throw new Error('Invalid source range #' + range);
    if (first !== last) starts.set(first, (starts.get(first) || '') + `<span class="range" id="${range}"></span>`);
  }
  return lines.map((line, i) => {
    if (!line && i === lines.length - 1) return '';
    const n = i + 1, prefix = spans.join('');
    for (const [tag] of line.matchAll(/<\/?span[^>]*>/g)) {
      if (tag.startsWith('</')) spans.pop();
      else spans.push(tag);
    }
    return `<span id="L${n}" class="line">${starts.get(n) || ''}<a href="#L${n}" data-n="${n}" aria-label="Line ${n}"></a>${prefix}${line}${'</span>'.repeat(spans.length)}</span>`;
  }).join('\n');
}

function code(text, lang = 'txt', ranges) {
  const language = hljs.getLanguage(lang) ? lang : 'txt';
  const label = ({ rust: 'Rust', sh: 'Shell', toml: 'TOML', txt: 'Text', yaml: 'YAML' })[language] || language;
  const html = hljs.highlight(text, { language }).value;
  return `<div class="snippet"><div><span>${escape(label)}</span><button type="button" class="copy"><svg viewBox="0 0 24 24"><path d="M9 9H20V21H9Z M15 6V3H4V15H6"/></svg>Copy</button></div><pre tabindex="0"><code>${ranges ? sourceLines(html, ranges) : html}</code></pre></div>`;
}

function render(page) {
  const markdown = read(input(page.src)).replace(/^\[API overview\].*$/m, '');
  const renderer = new Renderer();
  const marked = new Marked();
  renderer.code = ({ text, lang }) => code(text, lang);
  renderer.html = ({ text }) => escape(text).replace(/&lt;(\/?(?:details|summary|kbd))&gt;/g, '<$1>');
  renderer.image = ({ href, text }) => {
    // Keep badge links readable without loading remote images in the offline guide.
    if (href.startsWith('https://img.shields.io/')) return escape(text);
    const path = link(page.src, href);
    if (!path.startsWith('assets/')) throw new Error('Images must be local');
    const load = path.endsWith('/wordmark.svg') ? 'eager' : 'lazy';
    return `<img loading="${load}" src="${escape(path)}" alt="${escape(text)}">`;
  };
  renderer.link = function ({ href, tokens }) {
    const external = href.startsWith('https://') ? ' rel="noreferrer" class="external"' : '';
    return `<a href="${escape(link(page.src, href))}"${external}>${this.parser.parseInline(tokens)}</a>`;
  };
  renderer.heading = function ({ depth, tokens, text }) {
    if (tokens.length === 1 && tokens[0].type === 'image') text = tokens[0].text || page.title;
    const id = text.toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, '').replace(/ /g, '-');
    if (depth === 2) page.toc.push({ id, text });
    if (depth === 1) page.heading = text;
    const anchor = depth === 1 ? '' : `<a class="anchor" aria-label="Link to this section" href="#${id}">#</a>`;
    return `<h${depth} id="${id}">${this.parser.parseInline(tokens)}${anchor}</h${depth}>\n`;
  };
  renderer.table = function(token) {
    if (token.header.length === 2 && token.rows.some(row => row.every(c => c.text.includes('![')))) {
      const columns = token.header.map((cell, i) => {
        const title = this.parser.parseInline(cell.tokens);
        const rows = token.rows.map(row => this.parser.parseInline(row[i].tokens));
        return `<figure><figcaption>${title}</figcaption>${rows.map(r => `<div>${r}</div>`).join('')}</figure>`;
      });
      return '<div class="gallery">' + columns.join('') + '</div>';
    }
    return '<div class="table">' + Renderer.prototype.table.call(this, token) + '</div>';
  };
  renderer.paragraph = function(token) {
    const content = this.parser.parseInline(token.tokens);
    return content.startsWith('<strong>Account risk') ? `<aside class="risk">${content}</aside>` : `<p>${content}</p>`;
  };
  page.body = marked.parse(markdown, { renderer });
  for (const section of page.body.split(/(?=<h[12] id=)/)) {
    const match = section.match(/^<h([12]) id="([^"]+)">([^<]*)/);
    if (match) search.push({
      name: match[1] === '1' ? page.heading : match[3],
      group: page.title, url: page.file + (match[1] === '2' ? '#' + match[2] : ''),
      body: section.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').toLowerCase()
    });
  }
}

function layout(page) {
  const nav = list => list.map(item => `<a href="${item.file}"${item === page ? ' aria-current="page"' : ''}>${item.title}</a>`).join('');
  const index = api.indexOf(page);
  const adjacent = (item, next) => item ? `<a href="${item.file}"><small>${next ? 'Next →' : '← Previous'}</small>${item.title}</a>` : '<span></span>';
  const pager = index < 0 ? '' : `<nav class="pager" aria-label="Guide pages">${adjacent(api[index-1])}${adjacent(api[index+1] || {file: ref, title:'Rust reference'}, true)}</nav>`;
  return `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>${escape(page.heading || page.title)} · Zitter Docs</title>
<link rel="icon" href="assets/z.svg"><link rel="stylesheet" href="assets/guide.css">
<script defer src="assets/search.js"></script><script defer src="assets/guide.js"></script></head>
<body${page.source ? ' class="source"' : page.src === 'README.md' ? ' class="project"' : ''}><a href="#content" class="skip">Skip to content</a>
<header><div class="frame">
<button id="menu" aria-controls="nav" aria-expanded="false" aria-label="Open navigation"><svg viewBox="0 0 24 24"><path d="M3 6h18M3 12h18M3 18h18"/></svg></button>
<a class="brand" href="index.html"><img src="assets/z.svg" alt="" width="30" height="30">Zitter<span>Docs</span></a>
<button id="search"><svg viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg>Search<span> documentation</span><kbd>⌘ K</kbd></button>
<a class="reference" href="${ref}">Rust reference ↗</a></div></header>
<div class="frame layout">
<nav id="nav" aria-label="Documentation"><h2>Unofficial API</h2>${nav(api)}
<h2>Reference</h2><a href="${ref}">Rust API ↗</a><a href="reference/src/zitter_api/lib.rs.html">Crate source ↗</a>
<h2>Project</h2>${nav(pages.slice(5, -1))}
<a href="source-LICENSE.html">MIT license</a></nav>
<main id="content"><div class="meta">${page.source ? 'Source' : index < 0 ? 'Zitter' : 'zitter-api'} <span>v${escape(version)}</span></div>
<article>${page.body}</article>${pager}</main>
${page.toc.length ? `<nav id="toc" aria-label="Page contents"><h2>On this page</h2>${page.toc.map(t => `<a href="#${t.id}">${escape(t.text)}</a>`).join('')}</nav>` : ''}
</div>
<dialog aria-label="Search documentation"><div class="query"><input type="search" placeholder="Search documentation" aria-label="Search documentation" autocomplete="off"><button>Esc</button></div><div id="results"></div></dialog>
</body></html>`;
}

// A fresh rustdoc tree prevents older sources or other local projects from
// being included when an existing Cargo target is shared across builds.
mkdirSync(cargo, { recursive: true });
const target = mkdtempSync(join(realpathSync(cargo), 'zitter-guide-'));
const docs = join(target, 'doc');
function addReference(dir = '') {
  for (const f of readdirSync(join(docs, dir), { withFileTypes: true })) {
    if (f.name.startsWith('.')) continue;
    const rel = join(dir, f.name);
    if (f.isDirectory()) addReference(rel);
    else {
      const dest = join('reference', rel);
      copy(join(docs, rel), dest);
      if (rel.endsWith('.html')) {
        // With --no-deps, links in tracing's blanket trait documentation
        // reference unavailable dependency pages. Preserve the label.
        let html = read(join(stage, dest)).replace(
          /<a href="(?:super::Subscriber|super::Span::current\(\)|crate::Span|dispatcher#setting-the-default-subscriber)">(.*?)<\/a>/g,
          '$1'
        );
        if (rel === 'help.html' || rel === 'settings.html')
          html = html.replaceAll('href="./index.html"', 'href="zitter_api/index.html"');
        save(dest, html);
      }
    }
  }
}
try {
  execFileSync('cargo', ['doc', '--locked', '--offline', '-p', 'zitter-api', '--no-deps', '--target-dir', target], {stdio: 'inherit'});
  addReference();
} finally {
  rmSync(target, { recursive: true, force: true });
}
for (const name of ['guide.css', 'guide.js']) copy('scripts/guide/' + name, 'assets/' + name);
for (const name of ['Inter-Regular.ttf', 'Inter-SemiBold.ttf', 'Inter-LICENSE.txt']) copy('desktop/assets/' + name, 'assets/' + name);
copy('docs/brand/z.svg', 'assets/z.svg');
for (const page of pages) {
  render(page);
  save(page.file, layout(page));
}
for (const [src, {file, ranges}] of sources) {
  const text = read(input(src));
  const ext = extname(src).slice(1);
  const language = ({ rs:'rust', py:'python', yml:'yaml' })[ext] || ext || 'txt';
  const body = `<h1>${escape(basename(src))}</h1><p>${escape(src)}</p>${code(text, language, ranges)}`;
  save(file, layout({body, title: basename(src), toc: [], source: true}));
}
save('assets/search.js', 'window.guideIndex = ' + JSON.stringify(search) + ';');
for (const file of readdirSync(stage).filter(file => file.endsWith('.html'))) {
  for (const [, href] of read(join(stage, file)).matchAll(/(?:href|src)="([^"]+)"/g)) {
    if (href.startsWith('https://') || (file.startsWith('source-') && /^#L\d+$/.test(href))) continue;
    const [name, hash] = href.split('#');
    const dest = join(stage, name || file);
    if (!existsSync(dest) || (hash && !read(dest).includes('id="' + hash + '"')))
      throw new Error('Broken link from ' + file + ' to ' + href);
  }
}
// Keep a previous build outside dist so a release contains only the new site.
const backup = join(resolve('target'), 'api-docs-old-' + Date.now());
if (existsSync(out)) {
  if (!existsSync(join(out, 'assets/guide.js')) || !existsSync(join(out, ref)))
    throw new Error('Move the existing dist/api-docs directory before building.');
  mkdirSync(dirname(backup), { recursive: true });
  renameSync(out, backup);
}
renameSync(stage, out);
console.log(`Built ${pages.length} guides and project pages with ${search.length} search sections and offline Rust reference. Open dist/api-docs/index.html`);
