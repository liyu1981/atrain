// Generates dist/sitemap.xml with hreflang alternates for every indexed URL.
//
// Each generated locale route gets a URL and the full hreflang set. Routes with
// no translated body render English fallback until that locale's translation
// wave lands. The normative spec and global 404 are excluded.
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import localeConfig from '../src/i18n/locales.json' with { type: 'json' };

const SITE = 'https://liyu1981.github.io';
const BASE = '/atrain';
const LOCALES = localeConfig.map(({ code }) => code);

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
  // Every generated route exists and falls back to English until its translation
  // lands. The normative spec itself remains English-only.
  const available = page.key === 'atrain-spec' ? ['en'] : LOCALES;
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
