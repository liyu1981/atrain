#!/usr/bin/env node
// Render `spec/atrain-spec.md` into `website/docs/atrain-spec.html` so the
// published page and the spec document can never diverge. The page shell is
// taken from an existing docs page (archive-format.html) so it stays in the
// site's design; the sidebar link is also inserted into every other docs page
// and the docs index, idempotently.
//
// Usage: node website/tools/build-spec-page.mjs   (from anywhere)

import { readFileSync, writeFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const website = dirname(here);
const repoRoot = dirname(website);

const docsDir = join(website, 'docs');
const MD_PATH = join(repoRoot, 'spec', 'atrain-spec.md');
const TEMPLATE = join(docsDir, 'archive-format.html');
const OUT = join(docsDir, 'atrain-spec.html');

const PAGE_ID = 'atrain-spec';
const PAGE_TITLE = 'Atrain Spec';
const PAGE_LEDE =
  'The normative definition of the atrain archive format: layout, manifest, record model, hashes, catalogs, media, and links.';
const PAGE_DESC =
  'Normative spec for the atrain archive format: manifest fields, canonical records, shard integrity, catalogs, media packs, and links.';
const SIDEBAR_LI = (active) =>
  active
    ? `<li><a href="atrain-spec.html" class="active" aria-current="page">Atrain Spec</a></li>`
    : `<li><a href="atrain-spec.html">Atrain Spec</a></li>`;
const SIDEBAR_ANCHOR = '<li><a href="archive-format.html"';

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
  const trs = body.map((r) => `<tr>${cells(r).map((c) => `<td>${renderInline(c)}</td>`).join('')}</tr>`).join('\n');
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
      // simple two-pass: top-level items, nested appended inside their parent
      let html = '';
      let cur = null;
      const itemsHtml = [];
      for (const it of items) {
        if (it.nested && itemsHtml.length) {
          const last = itemsHtml[itemsHtml.length - 1];
          last.nested += `<ul>\n<li>${renderInline(it.text)}</li>\n`;
          continue;
        }
        const ordered = /^\d+\.\s/.test(it.raw);
        itemsHtml.push({ ordered, text: renderInline(it.text), nested: '' });
      }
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

const tpl = readFileSync(TEMPLATE, 'utf8');

function buildPage(content) {
  let html = tpl;
  html = html.replaceAll('Archive format — atrain docs', `${PAGE_TITLE} — atrain docs`);
  html = html.replaceAll(
    'Shard structure, hashes, catalogs, media packs, and the query database.',
    PAGE_DESC,
  );
  html = html.replaceAll(
    'https://liyu1981.github.io/atrain/docs/archive-format.html',
    'https://liyu1981.github.io/atrain/docs/atrain-spec.html',
  );
  // Sidebar: drop the active marker from the template page, add ours.
  html = html.replace(
    `${SIDEBAR_ANCHOR} class="active" aria-current="page">Archive format</a></li>`,
    `${SIDEBAR_ANCHOR}>Archive format</a></li>\n            ${SIDEBAR_LI(true)}`,
  );
  // Breadcrumb + article header.
  html = html.replace(
    '<span aria-current="page">Archive format</span>',
    `<span aria-current="page">${PAGE_TITLE}</span>`,
  );
  html = html.replace('<article class="doc-article prose" id="archive-format">', `<article class="doc-article prose" id="${PAGE_ID}">`);
  html = html.replace('<h1>Archive format</h1>', `<h1>${PAGE_TITLE}</h1>`);
  // (the desc replaceAll above already rewrote the template's lede text)
  html = html.replace(
    `<p class="page-lede">${PAGE_DESC}</p>`,
    `<p class="page-lede">${PAGE_LEDE}</p>
        <p><a href="atrain-spec.md" download>Download the spec as Markdown</a> — agents and tooling can read the original \`atrain-spec.md\` directly.</p>`,
  );
  // Article body: everything between the page-header close and </article>.
  // (Search after the <article> tag so the topbar's </header> is not matched.)
  const articleAt = html.indexOf('<article class="doc-article prose"');
  const start = html.indexOf('</header>', articleAt) + '</header>'.length;
  const end = html.indexOf('</article>');
  html = html.slice(0, start) + '\n' + content + '\n' + html.slice(end);
  // Pager: previous = archive-format, next = privacy-and-redaction.
  html = html.replace(
    /<a class="doc-pager-link" href="[^"]+"><span class="doc-pager-label">Previous<\/span><span class="doc-pager-title">[^<]+<\/span><\/a>/,
    '<a class="doc-pager-link" href="archive-format.html"><span class="doc-pager-label">Previous</span><span class="doc-pager-title">Archive format</span></a>',
  );
  html = html.replace(
    /<a class="doc-pager-link next" href="[^"]+"><span class="doc-pager-label">Next<\/span><span class="doc-pager-title">[^<]+<\/span><\/a>/,
    '<a class="doc-pager-link next" href="privacy-and-redaction.html"><span class="doc-pager-label">Next</span><span class="doc-pager-title">Privacy and redaction</span></a>',
  );
  return html;
}

writeFileSync(OUT, buildPage(mdToHtml(readFileSync(MD_PATH, 'utf8'))));
console.log(`wrote ${OUT}`);

// Publish the original Markdown next to the page so agents can download it.
writeFileSync(join(docsDir, 'atrain-spec.md'), readFileSync(MD_PATH, 'utf8'));
console.log(`wrote ${join(docsDir, 'atrain-spec.md')}`);

/* ------- keep every docs page's sidebar in sync (idempotent) ------- */

for (const f of readdirSync(docsDir).filter((f) => f.endsWith('.html') && f !== 'atrain-spec.html')) {
  const p = join(docsDir, f);
  let src = readFileSync(p, 'utf8');
  if (src.includes('atrain-spec.html')) continue;
  if (!src.includes(SIDEBAR_ANCHOR)) {
    console.warn(`skip ${f}: no archive-format sidebar entry`);
    continue;
  }
  src = src.replace(
    /(<li><a href="archive-format\.html"[^>]*>Archive format<\/a><\/li>)/,
    `$1\n            ${SIDEBAR_LI(false)}`,
  );
  writeFileSync(p, src);
  console.log(`sidebar + ${f}`);
}

/* ------- docs index: sidebar + card ------- */

const index = join(website, 'docs.html');
let idx = readFileSync(index, 'utf8');
if (!idx.includes('atrain-spec.html')) {
  idx = idx.replace(
    /(<li><a href="docs\/archive-format\.html">Archive format<\/a><\/li>)/,
    `$1\n            ${SIDEBAR_LI(false).replaceAll('href="atrain-spec.html"', 'href="docs/atrain-spec.html"')}`,
  );
  idx = idx.replace(
    /(<a class="doc-card" href="docs\/archive-format\.html">[\s\S]*?<\/a>)/,
    `$1\n          <a class="doc-card" href="docs/atrain-spec.html">\n            <h3>Atrain Spec</h3>\n            <p>The normative archive format: manifest fields, canonical records, hashes, catalogs, media, links.</p>\n            <span class="doc-card-link">Read more\n              <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"></path></svg>\n            </span>\n          </a>`,
  );
  writeFileSync(index, idx);
  console.log('sidebar + card docs.html');
}

/* ------- llms.txt ------- */

const llms = join(website, 'llms.txt');
let txt = readFileSync(llms, 'utf8');
if (!txt.includes('docs/atrain-spec.html')) {
  txt = txt.replace(
    /(- \[Archive format\]\([^)]+\): [^\n]+\n)/,
    `$1- [Atrain Spec](https://liyu1981.github.io/atrain/docs/atrain-spec.html): normative archive format definition.\n- [Atrain Spec (Markdown)](https://liyu1981.github.io/atrain/docs/atrain-spec.md): the original Markdown spec, downloadable.\n`,
  );
  writeFileSync(llms, txt);
  console.log('llms.txt');
}