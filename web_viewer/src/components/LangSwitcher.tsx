import { useTranslation } from 'react-i18next';
import { LOCALES, LOCALE_LABELS, setLocale, type Locale } from '~/i18n';

/** Topbar language switcher. A plain styled <select> (the topbar chrome is
 *  deliberately light); switching persists to localStorage + updates <html lang>. */
export function LangSwitcher() {
  const { t, i18n } = useTranslation();
  const resolved = i18n.resolvedLanguage as string | undefined;
  const current: Locale = (LOCALES as readonly string[]).includes(resolved ?? '')
    ? (resolved as Locale)
    : 'en';
  return (
    <span className="inline-flex items-center gap-1">
      <span className="sr-only">{t('lang.label')}</span>
      <select
        value={current}
        onChange={(e) => setLocale(e.target.value as Locale)}
        aria-label={t('lang.label')}
        className="rounded border bg-transparent px-1 py-0.5 text-xs"
        style={{ borderColor: 'var(--atrain-border)' }}
      >
        {LOCALES.map((l) => (
          <option key={l} value={l}>
            {LOCALE_LABELS[l]}
          </option>
        ))}
      </select>
    </span>
  );
}