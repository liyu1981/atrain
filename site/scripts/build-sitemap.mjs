// Generates dist/sitemap.xml with hreflang alternates for every indexed URL.
//
// A page contributes one <url> per locale it is actually available in: English
// always; a locale only when a body fragment for it exists on disk
// (bodies/<locale>/<key>.html). Untranslated pages therefore appear under their
// English URL only, so we never advertise English content as a translation.
// The 404 page is excluded (GitHub Pages serves one global /404.html).
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const SITE = 'https://liyu1981.github.io';
const BASE = '/atrain';
const LOCALES = ['en', 'zh'];

const manifest = JSON.parse(
  readFileSync(fileURLToPath(new URL('../src/content/pages.json', import.meta.url)), 'utf8')
);

function pageUrl(locale, path) {
  const prefix = locale === 'en' ? '' : `/${locale}`;
  const p =
    path === '' ? `${BASE}${prefix}/` : path === '404' ? `${BASE}${prefix}/404.html` : `${BASE}${prefix}/${path}.html`;
  return `${SITE}${p}`;
}

const entries = [];
for (const page of manifest) {
  if (page.kind === 'not-found') continue;
  const available = LOCALES.filter(
    (l) => l === 'en' || existsSync(fileURLToPath(new URL(`../src/content/bodies/${l}/${page.key}.html`, import.meta.url)))
  );
  for (const locale of available) {
    const alternates = [
      ...available.map((l) => ({ hreflang: l, href: pageUrl(l, page.path) })),
      { hreflang: 'x-default', href: pageUrl('en', page.path) },
    ];
    entries.push({ loc: pageUrl(locale, page.path), alternates });
  }
}

const xml =
  '<?xml version="1.0" encoding="UTF-8"?>\n' +
  '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n' +
  entries
    .map(
      (e) =>
        '  <url>\n' +
        `    <loc>${e.loc}</loc>\n` +
        e.alternates.map((a) => `    <xhtml:link rel="alternate" hreflang="${a.hreflang}" href="${a.href}"/>`).join('\n') +
        '\n  </url>'
    )
    .join('\n') +
  '\n</urlset>\n';

writeFileSync(fileURLToPath(new URL('../dist/sitemap.xml', import.meta.url)), xml);
console.log(`build-sitemap: wrote ${entries.length} URL(s)`);