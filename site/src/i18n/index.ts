// Locale registry + catalog lookup for the marketing site.
//
// Chrome (topbar, sidebar, footer, switcher, 404) is translated from these
// catalogs. Page bodies are per-locale HTML fragments (see content/pages.ts)
// with an English fallback, so a page missing a translation still renders.
import en from './en.json';
import zh from './zh.json';
import zhHant from './zh-Hant.json';
import ja from './ja.json';
import ko from './ko.json';
import pt from './pt.json';
import es from './es.json';
import fr from './fr.json';
import de from './de.json';
import ru from './ru.json';
import sv from './sv.json';
import da from './da.json';
import no from './no.json';
import fi from './fi.json';
import is from './is.json';
import localeConfig from './locales.json';

export const LOCALES = localeConfig.map(({ code }) => code);
export type Locale = (typeof localeConfig)[number]['code'];

export const DEFAULT_LOCALE: Locale = 'en';

// Label shown in the language switcher (native name).
export const LOCALE_LABELS = Object.fromEntries(localeConfig.map(({ code, label }) => [code, label])) as Record<Locale, string>;

const catalogs: Partial<Record<Locale, Record<string, unknown>>> = {
  en: en as Record<string, unknown>,
  zh: zh as Record<string, unknown>,
  'zh-Hant': zhHant as Record<string, unknown>,
  ja: ja as Record<string, unknown>,
  ko: ko as Record<string, unknown>,
  pt: pt as Record<string, unknown>,
  es: es as Record<string, unknown>,
  fr: fr as Record<string, unknown>,
  de: de as Record<string, unknown>,
  ru: ru as Record<string, unknown>,
  sv: sv as Record<string, unknown>,
  da: da as Record<string, unknown>,
  no: no as Record<string, unknown>,
  fi: fi as Record<string, unknown>,
  is: is as Record<string, unknown>,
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
  const value = lookup(catalogs[locale as Locale] ?? catalogs[DEFAULT_LOCALE], key);
  if (typeof value === 'string') return value;
  const fallback = lookup(catalogs[DEFAULT_LOCALE], key);
  if (typeof fallback === 'string') return fallback;
  return key;
}

/** Resolve a nested object (e.g. a whole catalog subtree) with English fallback. */
export function section<T = Record<string, unknown>>(locale: string, key: string): T {
  const value = lookup(catalogs[locale as Locale] ?? catalogs[DEFAULT_LOCALE], key);
  if (value && typeof value === 'object') return value as T;
  return lookup(catalogs[DEFAULT_LOCALE], key) as T;
}
