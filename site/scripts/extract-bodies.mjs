// Extracts each hand-written website page's per-page body into an Astro content
// fragment, and emits `pages.generated.ts` (the page registry).
//
// The site chrome (topbar, docs sidebar, footer, scripts) is NOT extracted — it
// becomes shared Astro components/layouts so it can be translated once. Only the
// page-specific body (the docs content pane / the home hero / the 404 card) and
// the docs "on this page" TOC land in fragments that can later get translations.
//
// Usage: node site/scripts/extract-bodies.mjs   (run from the repo root)
import { readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';

const ROOT = process.cwd();
const WEB = join(ROOT, 'website');
const OUT_BODIES = join(ROOT, 'site/src/content/bodies/en');
const OUT_TOS = join(ROOT, 'site/src/content/tos/en');

// The docs sidebar order — the source of truth for which docs pages exist and the
// sidebar component's structure. `headingKey` maps into the i18n catalog so the
// section headings can be translated.
const SIDEBAR = [
  { headingKey: 'gettingStarted', pages: ['installation', 'quick-start', 'core-concepts', 'atrain-spec', 'atrain-vs-atif'] },
  { headingKey: 'cli', pages: ['scanning-real-sessions', 'browsing-and-filtering', 'searching', 'inspecting-a-session', 'tags-notes-and-diffs', 'exporting', 'git-automation', 'configuration'] },
  { headingKey: 'tui', pages: ['terminal-ui'] },
  { headingKey: 'webViewer', pages: ['web-viewer'] },
  { headingKey: 'reference', pages: ['cli-reference', 'json-output-and-exit-codes', 'privacy-and-redaction', 'recovery-and-troubleshooting'] },
  { headingKey: 'project', pages: ['development', 'faq'] },
];
const DOC_SLUGS = SIDEBAR.flatMap((s) => s.pages);

function read(rel) {
  return readFileSync(join(WEB, rel), 'utf8');
}

// Pull the inner HTML of the first `<main ...>…</main>` element.
function extractMain(html) {
  const start = html.indexOf('<main');
  const openEnd = html.indexOf('>', start);
  const end = html.lastIndexOf('</main>');
  if (start === -1 || openEnd === -1 || end === -1) throw new Error('no <main> found');
  return html.slice(openEnd + 1, end).trim();
}

// Pull the docs "on this page" table of contents (whole <aside>), if present.
function extractToc(html) {
  const start = html.indexOf('<aside class="docs-toc"');
  if (start === -1) return '';
  const end = html.indexOf('</aside>', start);
  return html.slice(start, end + '</aside>'.length).trim();
}

// Rewrite relative asset references to absolute `/atrain/assets/…` so fragments
// resolve correctly regardless of page depth (or locale prefix). Only `assets/`
// paths are touched; intra-docs links stay relative so they remain locale-aware.
function absAssets(html) {
  return html
    .replace(/(["'(])(?:\.\.\/)+assets\//g, '$1/atrain/assets/')
    .replace(/(["'(])assets\//g, '$1/atrain/assets/');
}

function meta(html, name) {
  const m = html.match(new RegExp(`<meta name="${name}" content="([^"]*)"`));
  return m ? m[1] : '';
}
function title(html) {
  const m = html.match(/<title>([^<]*)<\/title>/);
  return m ? m[1].trim() : '';
}

for (const dir of [OUT_BODIES, OUT_TOS]) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
}

const pages = [];

function addPage({ key, kind, path, file, withToc }) {
  const html = read(file);
  const t = title(html).split(' — ')[0].trim();
  const body = absAssets(extractMain(html));
  const toc = withToc ? absAssets(extractToc(html)) : '';
  writeFileSync(join(OUT_BODIES, `${key}.html`), body + '\n');
  if (toc) writeFileSync(join(OUT_TOS, `${key}.toc.html`), toc + '\n');
  pages.push({
    key,
    kind,
    path,
    title: t,
    description: meta(html, 'description'),
    hasToc: Boolean(toc),
    file: `${key}.html`,
    tocFile: toc ? `${key}.toc.html` : null,
  });
}

// Home + docs index + 404 (plain <main>, no sidebar/TOC).
addPage({ key: 'home', kind: 'home', path: '', file: 'index.html', withToc: false });
addPage({ key: 'docs-index', kind: 'docs-index', path: 'docs', file: 'docs.html', withToc: true });
addPage({ key: 'not-found', kind: 'not-found', path: '404', file: '404.html', withToc: false });

// Docs pages (content pane + optional TOC; sidebar + footer are chrome).
for (const slug of DOC_SLUGS) {
  addPage({ key: slug, kind: 'doc', path: `docs/${slug}`, file: `docs/${slug}.html`, withToc: true });
}

// Emit a JSON manifest (page metadata only) for the sitemap + search builders so
// they don't have to parse TypeScript or depend on the hand-written website/.
const sectionOf = Object.fromEntries(SIDEBAR.flatMap((s) => s.pages.map((slug) => [slug, s.headingKey])));
const manifest = pages.map((p) => ({
  key: p.key,
  kind: p.kind,
  path: p.path,
  title: p.title,
  description: p.description,
  section: sectionOf[p.key] ?? null,
  hasToc: p.hasToc,
}));
writeFileSync(join(ROOT, 'site/src/content/pages.json'), JSON.stringify(manifest, null, 2) + '\n');

// Emit the registry. Page bodies (and docs TOCs) are imported with ?raw.
const ident = (key) => key.replace(/-/g, '_');
const imports = pages.flatMap((p) => {
  const out = [`import ${ident(p.key)}Body from './bodies/en/${p.file}?raw';`];
  if (p.tocFile) out.push(`import ${ident(p.key)}Toc from './tos/en/${p.tocFile}?raw';`);
  return out;
});
const entries = pages
  .map((p) => {
    const id = ident(p.key);
    const tocLine = p.tocFile ? `\n    toc: ${id}Toc,` : '';
    return [
      '  {',
      `    key: ${JSON.stringify(p.key)},`,
      `    kind: ${JSON.stringify(p.kind)},`,
      `    path: ${JSON.stringify(p.path)},`,
      `    title: ${JSON.stringify(p.title)},`,
      `    description: ${JSON.stringify(p.description)},`,
      `    hasToc: ${p.hasToc},${tocLine}`,
      `    body: { en: ${id}Body },`,
      '  }',
    ].join('\n');
  })
  .join(',\n');

writeFileSync(
  join(ROOT, 'site/src/content/pages.generated.ts'),
  '// Generated by site/scripts/extract-bodies.mjs — do not edit by hand.\n' +
    '// Per-locale overrides live in ./pages.ts.\n' +
    imports.join('\n') +
    '\n\n' +
    'export interface PageEntry {\n' +
    '  key: string;\n' +
    "  kind: 'home' | 'docs-index' | 'doc' | 'not-found';\n" +
    '  path: string;\n' +
    '  title: string;\n' +
    '  description: string;\n' +
    '  hasToc: boolean;\n' +
    '  toc?: string;\n' +
    '  body: { en: string; [locale: string]: string | undefined };\n' +
    '}\n\n' +
    `export const PAGES_BASE: PageEntry[] = [\n${entries},\n];\n\n` +
    `export const SIDEBAR_SECTIONS = ${JSON.stringify(SIDEBAR, null, 2)};\n`
);

console.log(`extracted ${pages.length} pages → site/src/content/bodies/en/`);
console.log(`wrote site/src/content/pages.generated.ts`);