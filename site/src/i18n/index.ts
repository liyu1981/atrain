// Locale registry + catalog lookup for the marketing site.
//
// Chrome (topbar, sidebar, footer, switcher, 404) is translated from these
// catalogs. Page bodies are per-locale HTML fragments (see content/pages.ts)
// with an English fallback, so a page missing a translation still renders.
import en from './en.json';
import zh from './zh.json';

export const LOCALES = ['en', 'zh'] as const;
export type Locale = (typeof LOCALES)[number];

export const DEFAULT_LOCALE: Locale = 'en';

// Label shown in the language switcher (native name).
export const LOCALE_LABELS: Record<Locale, string> = {
  en: 'English',
  zh: '中文',
};

const catalogs: Record<Locale, Record<string, unknown>> = {
  en: en as Record<string, unknown>,
  zh: zh as Record<string, unknown>,
};

export function isLocale(value: string): value is Locale {
  return (LOCALES as readonly string[]).includes(value);
}

function lookup(catalog: Record<string, unknown>, key: string): unknown {
  return key.split('.').reduce<unknown>((node, part) => {
    if (node && typeof node === 'object' && part in (node as Record<string, unknown>)) {
      return (node as Record<string, unknown>)[part];
    }
    return undefined;
  }, catalog);
}

/** Resolve a dotted key for `locale`, falling back to English, then the key. */
export function t(locale: string, key: string): string {
  const value = lookup(catalogs[locale] ?? catalogs[DEFAULT_LOCALE], key);
  if (typeof value === 'string') return value;
  const fallback = lookup(catalogs[DEFAULT_LOCALE], key);
  if (typeof fallback === 'string') return fallback;
  return key;
}

/** Resolve a nested object (e.g. a whole catalog subtree) with English fallback. */
export function section<T = Record<string, unknown>>(locale: string, key: string): T {
  const value = lookup(catalogs[locale] ?? catalogs[DEFAULT_LOCALE], key);
  if (value && typeof value === 'object') return value as T;
  return lookup(catalogs[DEFAULT_LOCALE], key) as T;
}