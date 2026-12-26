// URL helpers shared by the layouts/components.
//
// The site is served from GitHub Pages under `/atrain/`. Locale routing is
// explicit (see pages/[...path].astro): English lives at the root URLs
// (`/atrain/docs/installation.html`) and other locales are prefixed
// (`/atrain/zh/docs/installation.html`). Locale *roots* stay directories
// (`/atrain/zh/`), everything else is a `.html` file — scripts/normalize-urls.mjs
// enforces that shape after the Astro build.
export const SITE = 'https://liyu1981.github.io';
export const BASE = '/atrain';

/** Final (post-normalization) URL for a page path in a given locale. */
export function pageUrl(locale: string, path: string): string {
  // The normative archive spec has one canonical English page.
  if (path === 'docs/atrain-spec') locale = 'en';
  const prefix = locale === 'en' ? '' : `/${locale}`;
  // With trailingSlash: 'never', locale roots resolve at /<locale>, not
  // /<locale>/. Keep the default site root conventional for existing links.
  if (path === '') return locale === 'en' ? `${BASE}/` : `${BASE}${prefix}`;
  if (path === '404') return `${BASE}${prefix}/404.html`;
  return `${BASE}${prefix}/${path}.html`;
}

/** Absolute site URL (for canonical/og/hreflang). */
export function absoluteUrl(locale: string, path: string): string {
  return `${SITE}${pageUrl(locale, path)}`;
}

/** Path to a file in `public/assets/` (served at `/atrain/assets/…`). */
export function assetUrl(rel: string): string {
  return `${BASE}/assets/${rel}`;
}
