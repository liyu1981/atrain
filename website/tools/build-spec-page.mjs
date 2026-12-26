#!/usr/bin/env node
// Render `spec/atrain-spec.md` into the hand-written compatibility page and the
// Astro content fragment so the published page and normative source stay in sync.
//
// The script also owns the site-wide sync for this page, idempotently:
//   * sidebar entries on every docs page (and the docs index),
//   * the docs index card, the landing-page footer link, and llms.txt,
//   * the prev/next pager on every docs page, following PAGE_ORDER below.
//
// Usage: node website/tools/build-spec-page.mjs   (from anywhere)

import { readFileSync, writeFileSync, readdirSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const website = dirname(here);
const repoRoot = dirname(website);
const docsDir = join(website, 'docs');

const MD_PATH = join(repoRoot, 'spec', 'atrain-spec.md');
const TEMPLATE = join(docsDir, 'core-concepts.html'); // shell donor
const OUT = join(docsDir, 'atrain-spec.html');
const ASTRO_BODY = join(repoRoot, 'site', 'src', 'content', 'bodies', 'en', 'atrain-spec.html');
const ASTRO_TOC = join(repoRoot, 'site', 'src', 'content', 'tos', 'en', 'atrain-spec.toc.html');
const ASTRO_DOWNLOAD = join(repoRoot, 'site', 'public', 'docs', 'atrain-spec.md');
mkdirSync(dirname(ASTRO_DOWNLOAD), { recursive: true });

const PAGE_ID = 'atrain-spec';
const PAGE_TITLE = 'Atrain Spec';
const PAGE_LEDE =
  'The normative definition of the atrain archive format: layout, manifest, record model, hashes, catalogs, media, and links.';
const PAGE_DESC =
  'Normative spec for the atrain archive format: manifest fields, canonical records, shard integrity, catalogs, media packs, and links.';
const PAGE_EYEBROW = 'Getting started';

// Canonical reading order; drives the sidebar-independent prev/next pager.
const PAGE_ORDER = [
  ['installation', 'Installation'],
  ['quick-start', 'Quick start'],
  ['core-concepts', 'Core concepts'],
  [PAGE_ID, PAGE_TITLE],
  ['scanning-real-sessions', 'Scanning real sessions'],
  ['browsing-and-filtering', 'Browsing and filtering'],
  ['searching', 'Searching'],
  ['inspecting-a-session', 'Inspecting a session'],
  ['tags-notes-and-diffs', 'Tags, notes, and diffs'],
  ['exporting', 'Exporting'],
  ['git-automation', 'Git automation'],
  ['configuration', 'Configuration'],
  ['terminal-ui', 'Terminal UI'],
  ['web-viewer', 'Web Viewer'],
  ['cli-reference', 'CLI reference'],
  ['json-output-and-exit-codes', 'JSON output and exit codes'],
  ['privacy-and-redaction', 'Privacy and redaction'],
  ['recovery-and-troubleshooting', 'Recovery and troubleshooting'],
  ['development', 'Development'],
  ['faq', 'FAQ'],
];

const TITLES = Object.fromEntries(PAGE_ORDER);

/* ---------------- markdown → html (spec-syntax subset) ---------------- */

const escapeHtml = (s) =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

const slug = (s) =>
  s
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');

/** Inline markup: `code`, [text](url), **bold**. Input is raw (unescaped). */
function renderInline(raw) {
  const re = /`([^`]+)`|\[([^\]]+)\]\(([^)]+)\)|\*\*([^*]+)\*\*/g;
  let out = '';
  let last = 0;
  for (const m of raw.matchAll(re)) {
    out += escapeHtml(raw.slice(last, m.index));
    if (m[1] !== undefined) out += `<code>${escapeHtml(m[1])}</code>`;
    else if (m[2] !== undefined) out += `<a href="${escapeHtml(m[3])}">${escapeHtml(m[2])}</a>`;
    else out += `<strong>${escapeHtml(m[4])}</strong>`;
    last = m.index + m[0].length;
  }
  out += escapeHtml(raw.slice(last));
  return out;
}

const CODE_BLOCK = (code) =>
  `<div class="highlight"><pre><span></span><code>${escapeHtml(code.replace(/\n$/, ''))}\n</code></pre></div>`;

const TABLE = (rows) => {
  const [head, body] = rows;
  const cells = (line) =>
    line
      .replace(/^\|/, '')
      .replace(/\|$/, '')
      .split('|')
      .map((c) => c.trim());
  const th = cells(head).map((c) => `<th>${renderInline(c)}</th>`).join('');
  const trs = body
    .map((r) => `<tr>${cells(r).map((c) => `<td>${renderInline(c)}</td>`).join('')}</tr>`)
    .join('\n');
  return `<table>\n<thead><tr>${th}</tr></thead>\n<tbody>\n${trs}\n</tbody>\n</table>`;
};

function mdToHtml(md) {
  const lines = md.split('\n');
  const out = [];
  let i = 0;
  let para = [];
  const flushPara = () => {
    if (para.length) {
      out.push(`<p>${renderInline(para.join(' '))}</p>`);
      para = [];
    }
  };
  while (i < lines.length) {
    const line = lines[i];
    if (/^```/.test(line)) {
      flushPara();
      const code = [];
      i += 1;
      while (i < lines.length && !/^```/.test(lines[i])) code.push(lines[i++]);
      i += 1;
      out.push(CODE_BLOCK(code.join('\n')));
      continue;
    }
    const h = /^(#{1,4})\s+(.*)$/.exec(line);
    if (h) {
      flushPara();
      const level = h[1].length;
      if (level === 1) {
        i += 1;
        continue; // the page shell provides the h1
      }
      const id = `${PAGE_ID}--${slug(h[2])}`;
      out.push(`<h${level} id="${id}">${renderInline(h[2])}</h${level}>`);
      i += 1;
      continue;
    }
    if (/^(-{3,}|\*{3,})\s*$/.test(line)) {
      flushPara();
      out.push('<hr>');
      i += 1;
      continue;
    }
    if (line.trim().startsWith('|')) {
      flushPara();
      const rows = [];
      while (i < lines.length && lines[i].trim().startsWith('|')) {
        rows.push(lines[i].trim());
        i += 1;
      }
      if (rows.length >= 2 && /^\|[\s:|-]+\|$/.test(rows[1])) {
        out.push(TABLE([rows[0], rows.slice(2)]));
      }
      continue;
    }
    const li = /^(\s*)([-*]|\d+\.)\s+(.*)$/.exec(line);
    if (li) {
      flushPara();
      const items = [];
      while (i < lines.length) {
        const m = /^(\s*)([-*]|\d+\.)\s+(.*)$/.exec(lines[i]);
        if (!m) break;
        items.push({ raw: lines[i], text: m[3], nested: m[1].length >= 2 });
        i += 1;
      }
      const itemsHtml = [];
      for (const it of items) {
        if (it.nested && itemsHtml.length) {
          itemsHtml[itemsHtml.length - 1].nested += `<ul>\n<li>${renderInline(it.text)}</li>\n`;
          continue;
        }
        itemsHtml.push({ ordered: /^\d+\.\s/.test(it.raw), text: renderInline(it.text), nested: '' });
      }
      let html = '';
      let prevOrdered = null;
      for (const it of itemsHtml) {
        if (prevOrdered !== it.ordered) {
          if (prevOrdered !== null) html += prevOrdered ? '</ol>\n' : '</ul>\n';
          html += it.ordered ? '<ol>\n' : '<ul>\n';
          prevOrdered = it.ordered;
        }
        html += `<li>${it.text}${it.nested ? `${it.nested}</li>\n` : '</li>\n'}`;
      }
      if (prevOrdered !== null) html += prevOrdered ? '</ol>\n' : '</ul>\n';
      out.push(html);
      continue;
    }
    if (line.trim() === '') {
      flushPara();
      i += 1;
      continue;
    }
    para.push(line.trim());
    i += 1;
  }
  flushPara();
  return out.join('\n');
}

/* ---------------- template surgery ---------------- */

function buildPage(content) {
  let html = readFileSync(TEMPLATE, 'utf8');
  html = html.replace(/<title>[^<]*<\/title>/, `<title>${PAGE_TITLE} — atrain docs</title>`);
  html = html.replace(
    /<meta name="description" content="[^"]*">/,
    `<meta name="description" content="${PAGE_DESC}">`,
  );
  html = html.replace(
    /<meta property="og:title" content="[^"]*">/,
    `<meta property="og:title" content="${PAGE_TITLE} — atrain docs">`,
  );
  html = html.replace(
    /<meta property="og:description" content="[^"]*">/,
    `<meta property="og:description" content="${PAGE_DESC}">`,
  );
  html = html.replaceAll(
    /<link rel="canonical" href="[^"]*">/g,
    '<link rel="canonical" href="https://liyu1981.github.io/atrain/docs/atrain-spec.html">',
  );
  html = html.replace(
    /<meta property="og:url" content="[^"]*">/,
    '<meta property="og:url" content="https://liyu1981.github.io/atrain/docs/atrain-spec.html">',
  );

  // Sidebar: clear any active marker and any pre-existing spec entry (the
  // shell donor page may already carry one), then mark the spec page active.
  html = html.replace(/ class="active" aria-current="page"/g, '');
  html = html.replace(
    /\n\s*<li><a href="atrain-spec\.html"[^>]*>[^<]*<\/a><\/li>/g,
    '',
  );
  html = html.replace(
    /(<li><a href="core-concepts\.html"[^>]*>Core concepts<\/a><\/li>)/,
    `$1\n            <li><a href="atrain-spec.html" class="active" aria-current="page">${PAGE_TITLE}</a></li>`,
  );

  html = html.replace(
    /<span aria-current="page">[^<]*<\/span>/,
    `<span aria-current="page">${PAGE_TITLE}</span>`,
  );
  html = html.replace(
    /<article class="doc-article prose" id="[^"]*">/,
    `<article class="doc-article prose" id="${PAGE_ID}">`,
  );
  html = html.replace(/<p class="eyebrow">[^<]*<\/p>/, `<p class="eyebrow">${PAGE_EYEBROW}</p>`);
  html = html.replace(/<h1>[^<]*<\/h1>/, `<h1>${PAGE_TITLE}</h1>`);
  html = html.replace(
    /<p class="page-lede">[^<]*<\/p>/,
    `<p class="page-lede">${PAGE_LEDE}</p>\n        <p><a href="atrain-spec.md" download>Download the spec as Markdown</a> — agents and tooling can read the original \`atrain-spec.md\` directly.</p>`,
  );

  // Article body: everything between the page-header close and </article>.
  const articleAt = html.indexOf('<article class="doc-article prose"');
  const start = html.indexOf('</header>', articleAt) + '</header>'.length;
  const end = html.indexOf('</article>');
  html = html.slice(0, start) + '\n' + content + '\n' + html.slice(end);

  html = html.replace(/<nav class="doc-pager"[\s\S]*?<\/nav>/, pagerHtml(PAGE_ID));
  return html;
}

/* ---------------- pager ---------------- */

function pagerHtml(id) {
  const i = PAGE_ORDER.findIndex(([p]) => p === id);
  let inner = '';
  if (i > 0) {
    const [href, title] = PAGE_ORDER[i - 1];
    inner += `\n          <a class="doc-pager-link" href="${href}.html"><span class="doc-pager-label">Previous</span><span class="doc-pager-title">${title}</span></a>`;
  }
  if (i >= 0 && i < PAGE_ORDER.length - 1) {
    const [href, title] = PAGE_ORDER[i + 1];
    inner += `\n          <a class="doc-pager-link next" href="${href}.html"><span class="doc-pager-label">Next</span><span class="doc-pager-title">${title}</span></a>`;
  }
  return `<nav class="doc-pager" aria-label="More documentation">${inner}\n      </nav>`;
}

/* ---------------- run ---------------- */

const rendered = buildPage(mdToHtml(readFileSync(MD_PATH, 'utf8')));
writeFileSync(OUT, rendered);
console.log(`wrote ${OUT}`);

const mainStart = rendered.indexOf('<main');
const mainOpenEnd = rendered.indexOf('>', mainStart);
const mainEnd = rendered.lastIndexOf('</main>');
if (mainStart < 0 || mainOpenEnd < 0 || mainEnd < 0) throw new Error('generated spec page has no main element');
writeFileSync(ASTRO_BODY, rendered.slice(mainOpenEnd + 1, mainEnd).trim() + '\n');
const tocStart = rendered.indexOf('<aside class="docs-toc"');
if (tocStart >= 0) {
  const tocEnd = rendered.indexOf('</aside>', tocStart);
  writeFileSync(ASTRO_TOC, rendered.slice(tocStart, tocEnd + '</aside>'.length) + '\n');
}
writeFileSync(ASTRO_DOWNLOAD, readFileSync(MD_PATH, 'utf8'));
console.log(`wrote Astro body ${ASTRO_BODY}`);

// Publish the original Markdown next to the page so agents can download it.
writeFileSync(join(docsDir, 'atrain-spec.md'), readFileSync(MD_PATH, 'utf8'));
console.log(`wrote ${join(docsDir, 'atrain-spec.md')}`);

/* ------- sidebar sync on every docs page (idempotent) ------- */

const FOOTER_RE = /<a href="([^"]*docs\/)archive-format\.html[^"]*">(?:Archive format|Atrain Spec)<\/a>/g;
const fixFooters = (src) =>
  src.replace(FOOTER_RE, (_, pre) => `<a href="${pre}atrain-spec.html">${PAGE_TITLE}</a>`);

const stripLi = (src, href) =>
  src.replace(
    new RegExp(`\\n\\s*<li><a href="${href}[^"]*"[^>]*>[^<]*</a></li>`, 'g'),
    '',
  );

for (const f of readdirSync(docsDir).filter((f) => f.endsWith('.html'))) {
  const p = join(docsDir, f);
  let src = readFileSync(p, 'utf8');
  let dirty = false;
  const stripped = stripLi(src, 'archive-format.html');
  if (stripped !== src) dirty = true;
  src = stripped;
  const strippedSpec = stripLi(src, 'atrain-spec.html');
  if (strippedSpec !== src) dirty = true;
  src = strippedSpec;
  if (!src.includes('core-concepts.html')) {
    console.warn(`skip sidebar ${f}: no core-concepts entry`);
  } else {
    src = src.replace(
      /(<li><a href="core-concepts\.html"[^>]*>Core concepts<\/a><\/li>)/,
      `$1\n            ${
        f === 'atrain-spec.html'
          ? `<li><a href="atrain-spec.html" class="active" aria-current="page">${PAGE_TITLE}</a></li>`
          : `<li><a href="atrain-spec.html">${PAGE_TITLE}</a></li>`
      }`,
    );
    dirty = true;
  }
  const footed = fixFooters(src);
  if (footed !== src) dirty = true;
  src = footed;
  // Pager follows the canonical order on every page.
  const id = f.replace(/\.html$/, '');
  if (TITLES[id]) {
    const paged = src.replace(/<nav class="doc-pager"[\s\S]*?<\/nav>/, pagerHtml(id));
    if (paged !== src) dirty = true;
    src = paged;
  }
  if (dirty) {
    writeFileSync(p, src);
    console.log(`synced ${f}`);
  }
}

/* ------- docs index: sidebar + card ------- */

const index = join(website, 'docs.html');
let idx = readFileSync(index, 'utf8');
idx = fixFooters(idx);
if (idx.includes('archive-format')) {
  idx = stripLi(idx, 'docs/archive-format.html');
  idx = idx.replace(/\n\s*<a class="doc-card" href="docs\/archive-format\.html">[\s\S]*?<\/a>/, '');
  writeFileSync(index, idx);
  console.log('docs.html: removed archive-format');
}
// Sidebar: always reposition the spec entry right after Core concepts.
idx = stripLi(idx, 'docs/atrain-spec.html');
idx = idx.replace(
  /(<li><a href="docs\/core-concepts\.html"[^>]*>Core concepts<\/a><\/li>)/,
  `$1\n            <li><a href="docs/atrain-spec.html">${PAGE_TITLE}</a></li>`,
);
if (!idx.includes('doc-card" href="docs/atrain-spec.html')) {
  idx = idx.replace(
    /(<a class="doc-card" href="docs\/core-concepts\.html">[\s\S]*?<\/a>)/,
    `$1\n          <a class="doc-card" href="docs/atrain-spec.html">\n            <h3>${PAGE_TITLE}</h3>\n            <p>The normative archive format: manifest fields, canonical records, hashes, catalogs, media, links.</p>\n            <span class="doc-card-link">Read more\n              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"></path></svg>\n            </span>\n          </a>`,
  );
}
writeFileSync(index, idx);
console.log('docs.html: synced');

/* ------- landing page footer ------- */

const landing = join(website, 'index.html');
let home = readFileSync(landing, 'utf8');
if (home.includes('docs/archive-format.html')) {
  home = home.replace(
    /<a href="docs\/archive-format\.html">Archive format<\/a>/,
    `<a href="docs/atrain-spec.html">${PAGE_TITLE}</a>`,
  );
  writeFileSync(landing, home);
  console.log('index.html footer');
}

/* ------- llms.txt ------- */

const llms = join(website, 'llms.txt');
let txt = readFileSync(llms, 'utf8');
const before = txt;
txt = txt.replace(/- \[Archive format\]\([^)]*\): [^\n]*\n/, '');
if (!txt.includes('docs/atrain-spec.html')) {
  txt = txt.replace(
    /(- \[Core concepts\]\([^)]*\): [^\n]*\n)/,
    `$1- [Atrain Spec](https://liyu1981.github.io/atrain/docs/atrain-spec.html): normative archive format definition.\n`,
  );
}
if (!txt.includes('docs/atrain-spec.md')) {
  txt = txt.replace(
    /(- \[Atrain Spec\]\([^)]*\): [^\n]*\n)/,
    `$1- [Atrain Spec (Markdown)](https://liyu1981.github.io/atrain/docs/atrain-spec.md): the original Markdown spec, downloadable.\n`,
  );
}
if (txt !== before) {
  writeFileSync(llms, txt);
  console.log('llms.txt');
}
