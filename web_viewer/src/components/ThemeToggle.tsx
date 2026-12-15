// Dark/light theme toggle. The resolved theme lives in `data-theme` on <html>
// (applied before first paint by the inline script in __root.tsx, which also
// drives Tailwind's dark: variant). The choice is persisted in localStorage.
import { useCallback, useEffect, useState } from 'react';

type Theme = 'light' | 'dark';
const STORAGE_KEY = 'atrain-theme';

function systemTheme(): Theme {
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

function savedTheme(): Theme | null {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return v === 'light' || v === 'dark' ? v : null;
  } catch {
    return null;
  }
}

export function ThemeToggle() {
  // null until mounted: the server/prerender has no theme resolved yet, and
  // the inline script has already set data-theme on <html> client-side.
  const [theme, setTheme] = useState<Theme | null>(null);

  useEffect(() => {
    const resolve = (): Theme =>
      savedTheme() ??
      (document.documentElement.dataset.theme as Theme | undefined) ??
      systemTheme();
    setTheme(resolve());
    // Follow the OS while the user hasn't made an explicit choice.
    if (savedTheme()) return;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = () => setTheme(systemTheme());
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const toggle = useCallback(() => {
    setTheme((prev) => {
      const next: Theme = (prev ?? 'dark') === 'dark' ? 'light' : 'dark';
      document.documentElement.dataset.theme = next;
      try {
        localStorage.setItem(STORAGE_KEY, next);
      } catch {
        /* private mode etc. — theme still applies for this page */
      }
      return next;
    });
  }, []);

  const next = theme === 'light' ? 'dark' : 'light';
  return (
    <button
      type="button"
      onClick={toggle}
      aria-label={`Switch to ${next} theme`}
      title={`Switch to ${next} theme`}
      className="inline-flex h-7 w-7 items-center justify-center rounded-full border text-sm transition hover:opacity-80"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <span aria-hidden="true">{theme === 'dark' ? '☀' : '☾'}</span>
    </button>
  );
}