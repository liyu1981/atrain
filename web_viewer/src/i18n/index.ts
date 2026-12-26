// react-i18next setup for the web viewer. The viewer is a client-rendered SPA
// (doc/i18n-plan.md wave B): strings are bundled, the locale is chosen at
// runtime, and nothing is requested per language. Detection order is
// localStorage → navigator.language → English; zh-Hant deliberately does NOT
// fall back to zh (it falls through to English) until a zh-Hant catalog exists.
import i18next from 'i18next';
import { initReactI18next } from 'react-i18next';
import en from './en';
import zh from './zh';

export const LOCALES = ['en', 'zh'] as const;
export type Locale = (typeof LOCALES)[number];

export const LOCALE_LABELS: Record<Locale, string> = {
  en: 'English',
  zh: '中文',
};

const STORAGE_KEY = 'atrain-lang';

function isLocale(v: unknown): v is Locale {
  return v === 'en' || v === 'zh';
}

/** Resolve the active locale: stored choice → browser language → English. */
export function detectLocale(): Locale {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (isLocale(saved)) return saved;
  } catch {
    /* storage unavailable (private mode / SSR) — fall through */
  }
  if (typeof navigator !== 'undefined') {
    // Only Simplified Chinese maps to zh; zh-Hant/zh-TW/zh-HK fall through to
    // English (never to zh — doc/i18n-plan.md decision D3).
    if (/^zh(?:-Hans)?$/i.test(navigator.language)) return 'zh';
  }
  return 'en';
}

void i18next.use(initReactI18next).init({
  resources: {
    en: { translation: en },
    zh: { translation: zh },
  },
  // Default to English on the server / first pass so SSR and the first client
  // render agree; RootLayout syncs <html lang> to the detected locale after
  // mount (see LANG_INIT_SCRIPT for the pre-paint DOM value).
  lng: 'en',
  fallbackLng: 'en',
  interpolation: { escapeValue: false },
});

/** Apply the detected locale once on the client (after mount). */
export function applyDetectedLocale(): Locale {
  const l = detectLocale();
  if (l !== i18next.language) void i18next.changeLanguage(l);
  return l;
}

/** Persist + apply a locale, keeping <html lang> in sync. */
export function setLocale(l: Locale): void {
  try {
    localStorage.setItem(STORAGE_KEY, l);
  } catch {
    /* ignore */
  }
  void i18next.changeLanguage(l);
  if (typeof document !== 'undefined') document.documentElement.lang = l;
}

export default i18next;