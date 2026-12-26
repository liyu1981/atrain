// Three-state theme control: light / dark / system. The resolved theme lives
// in `data-theme` on <html> (applied before first paint by the inline script in
// __root.tsx, which also drives Tailwind's dark: variant). The chosen mode is
// persisted in localStorage; "system" follows the OS and live-updates on change.
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

type Mode = 'light' | 'dark' | 'system';
const STORAGE_KEY = 'atrain-theme';
const ORDER: Mode[] = ['light', 'dark', 'system'];

function savedMode(): Mode {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return v === 'light' || v === 'dark' ? v : 'system';
  } catch {
    return 'system';
  }
}

function resolveMode(mode: Mode): 'light' | 'dark' {
  if (mode !== 'system') return mode;
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

export function ThemeToggle() {
  const { t } = useTranslation();
  // 'system' until mounted: the server/prerender has no choice stored yet, and
  // the inline script has already resolved data-theme client-side.
  const [mode, setMode] = useState<Mode>('system');

  useEffect(() => {
    const apply = (m: Mode) => {
      const r = resolveMode(m);
      document.documentElement.dataset.theme = r;
      // ReAgent styles its dark surfaces off a `.dark` class.
      document.documentElement.classList.toggle('dark', r === 'dark');
    };
    const initial = savedMode();
    setMode(initial);
    apply(initial);
    // Follow the OS while the stored mode is "system".
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = () => {
      if (savedMode() === 'system') apply('system');
    };
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const cycle = useCallback(() => {
    setMode((prev) => {
      const next = ORDER[(ORDER.indexOf(prev) + 1) % ORDER.length];
      try {
        localStorage.setItem(STORAGE_KEY, next);
      } catch {
        /* private mode etc. — theme still applies for this page */
      }
      const r = resolveMode(next);
      document.documentElement.dataset.theme = r;
      document.documentElement.classList.toggle('dark', r === 'dark');
      return next;
    });
  }, []);

  const next = ORDER[(ORDER.indexOf(mode) + 1) % ORDER.length];
  const icon = mode === 'system' ? '◐' : resolveMode(mode) === 'dark' ? '☾' : '☀';
  return (
    <button
      type="button"
      onClick={cycle}
      aria-label={t('theme.aria', { mode: t(`theme.${mode}`), next: t(`theme.${next}`) })}
      title={t('theme.title', { mode: t(`theme.${mode}`), next: t(`theme.${next}`) })}
      className="inline-flex h-7 w-7 items-center justify-center rounded-full border text-sm transition hover:opacity-80"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <span aria-hidden="true">{icon}</span>
    </button>
  );
}