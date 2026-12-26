// Page registry for the marketing site.
//
// `pages.generated.ts` (produced by scripts/extract-bodies.mjs) owns the English
// bodies + page metadata. This file layers optional per-locale body overrides on
// top: when a page has no translation for the active locale, the route falls back
// to English (see `resolveBody`).
//
// To add a translation: drop the fragment at `bodies/<locale>/<key>.html` and wire
// it into `bodyOverrides` below (import + entry).
import { PAGES_BASE, SIDEBAR_SECTIONS, type PageEntry } from './pages.generated';
import installationZh from './bodies/zh/installation.html?raw';

// Per-locale body overrides: page key → locale → fragment. Only translated pages
// appear here; everything else falls back to English at render time.
const bodyOverrides: Record<string, Partial<Record<'zh', string>>> = {
  installation: { zh: installationZh },
};

export const PAGES: PageEntry[] = PAGES_BASE.map((page) => ({
  ...page,
  body: { en: page.body.en, zh: bodyOverrides[page.key]?.zh },
}));

export { SIDEBAR_SECTIONS };
export type { PageEntry };

/** Resolve the body fragment for a page + locale, falling back to English. */
export function resolveBody(page: PageEntry, locale: string): string {
  if (locale !== 'en' && page.body[locale as 'zh']) {
    return page.body[locale as 'zh'] as string;
  }
  return page.body.en;
}

/** True when a page has a real translation for `locale` (not just an English fallback). */
export function hasTranslation(page: PageEntry, locale: string): boolean {
  return locale !== 'en' && Boolean(page.body[locale as 'zh']);
}