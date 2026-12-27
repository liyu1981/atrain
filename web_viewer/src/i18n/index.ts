// react-i18next setup for the web viewer. The viewer is a client-rendered SPA
// (doc/i18n-plan.md wave B): strings are bundled, the locale is chosen at
// runtime, and nothing is requested per language. Detection order is
// localStorage → navigator.language → English. zh-Hant is a first-class
// locale and deliberately never falls back to zh (doc/i18n-plan.md D3).
import i18next from 'i18next';
import { initReactI18next } from 'react-i18next';
import en from './en';
import zh from './zh';
import zhHant from './zh-Hant';
import ja from './ja';
import ko from './ko';
import pt from './pt';
import es from './es';
import fr from './fr';
import de from './de';
import ru from './ru';
import sv from './sv';
import da from './da';
import no from './no';
import fi from './fi';
import is from './is';

export const LOCALES = ['en', 'zh', 'zh-Hant', 'ja', 'ko', 'pt', 'es', 'fr', 'de', 'ru', 'sv', 'da', 'no', 'fi', 'is'] as const;
export type Locale = (typeof LOCALES)[number];

export const LOCALE_LABELS: Record<Locale, string> = {
  en: 'English',
  zh: '简体中文',
  'zh-Hant': '繁體中文',
  ja: '日本語',
  ko: '한국어',
  pt: 'Português (Brasil)',
  es: 'Español',
  fr: 'Français',
  de: 'Deutsch',
  ru: 'Русский',
  sv: 'Svenska',
  da: 'Dansk',
  no: 'Norsk bokmål',
  fi: 'Suomi',
  is: 'Íslenska',
};

const STORAGE_KEY = 'atrain-lang';

function isLocale(v: unknown): v is Locale {
  return (LOCALES as readonly string[]).includes(v as string);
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
    const lang = navigator.language.replace(/_/g, '-');
    // Traditional Chinese variants map to zh-Hant — never to zh (D3).
    if (/^zh-Hant/i.test(lang) || /^zh-(?:TW|HK|MO)(?:-|$)/i.test(lang)) return 'zh-Hant';
    if (/^zh(?:-Hans)?(?:-CN)?$/i.test(lang)) return 'zh';
    if (/^ja/i.test(lang)) return 'ja';
    if (/^ko/i.test(lang)) return 'ko';
    if (/^pt/i.test(lang)) return 'pt';
    if (/^es/i.test(lang)) return 'es';
    if (/^fr/i.test(lang)) return 'fr';
    if (/^de/i.test(lang)) return 'de';
    if (/^ru/i.test(lang)) return 'ru';
    if (/^sv/i.test(lang)) return 'sv';
    if (/^da/i.test(lang)) return 'da';
    // Norwegian: generic (no), Bokmål (nb), Nynorsk (nn) all map to the
    // Bokmål catalog. Tightened to avoid matching e.g. no other "n*" langs.
    if (/^(?:nb|nn|no)/i.test(lang)) return 'no';
    // Finnish only on "fi" / "fi-XX" — not "fil" (Filipino).
    if (/^fi(?:-|$)/i.test(lang)) return 'fi';
    if (/^is/i.test(lang)) return 'is';
  }
  return 'en';
}

void i18next.use(initReactI18next).init({
  resources: {
    en: { translation: en },
    zh: { translation: zh },
    'zh-Hant': { translation: zhHant },
    ja: { translation: ja },
    ko: { translation: ko },
    pt: { translation: pt },
    es: { translation: es },
    fr: { translation: fr },
    de: { translation: de },
    ru: { translation: ru },
    sv: { translation: sv },
    da: { translation: da },
    no: { translation: no },
    fi: { translation: fi },
    is: { translation: is },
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