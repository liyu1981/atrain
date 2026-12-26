/// <reference types="vite/client" />
import {
  HeadContent,
  Link,
  Outlet,
  Scripts,
  createRootRoute,
} from '@tanstack/react-router';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useSetAtom } from 'jotai';
import { useEffect, useState } from 'react';
import { onlineAtom } from '~/app/atoms';
import { GlassSurfaceProvider } from '@/components/liquid-glass';
import { GlassToaster } from '@/components/liquid-glass/glass-toast';
import { ThemeToggle } from '~/components/ThemeToggle';
import appCss from '~/styles/app.css?url';
import logoUrl from '~/assets/logo.svg';

/** Applies the resolved theme before first paint (no flash); see ThemeToggle.
 *  The stored mode is light/dark/system (unset = system); data-theme always
 *  holds the resolved value so Tailwind's dark: variant matches the CSS
 *  variables, and system mode live-updates when the OS preference changes. */
const THEME_INIT_SCRIPT = `try{var t=localStorage.getItem('atrain-theme');if(t!=='light'&&t!=='dark')t='system';var r=function(m){return m==='system'?(window.matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'):m;};var d=function(x){document.documentElement.dataset.theme=x;document.documentElement.classList.toggle('dark',x==='dark');};d(r(t));if(t==='system'){window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change',function(){d(r('system'));});}}catch(e){}`;

export const SITE_URL = 'https://liyu1981.github.io/atrain/';
export const REPO_URL = 'https://github.com/liyu1981/atrain';

const REPO_ISSUES_URL = `${REPO_URL}/issues`;
const REPO_LICENSE_URL = `${REPO_URL}/blob/master/LICENSE`;

/**
 * Mobile-browser heuristic for the “desktop required” gate: phone/tablet UA
 * patterns, plus iPadOS 13+ (reports as Macintosh but has multi-touch).
 * Desktops with touchscreens stay desktop — the UA patterns don't match them.
 */
export function isMobileBrowser(): boolean {
  if (typeof navigator === 'undefined') return false;
  const ua = navigator.userAgent;
  if (
    /Android|iPhone|iPad|iPod|IEMobile|Opera Mini|webOS|BlackBerry/i.test(ua)
  ) {
    return true;
  }
  return /Macintosh/.test(ua) && navigator.maxTouchPoints > 1;
}

function MobileSorryPage() {
  return (
    <div className="mx-auto flex max-w-md flex-col items-center gap-4 p-6 text-center">
      <h1 className="text-xl font-semibold">Desktop browser required</h1>
      <p className="atrain-muted text-sm">
        Sorry — the atrain web viewer is not available on mobile browsers. The
        session tables, keyboard search, and the assistant tab are built for a
        desktop screen; please open the viewer on a desktop or laptop.
      </p>
      <a href={SITE_URL} className="text-sm underline">
        atrain website
      </a>
    </div>
  );
}

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: 'utf-8' },
      { name: 'viewport', content: 'width=device-width, initial-scale=1' },
      {
        title: 'atrain web viewer — browse agent trajectory archives',
      },
      {
        name: 'description',
        content:
          'Offline-first, read-only browser for atrain archives published on GitHub. Shards are cached in OPFS and browsed locally.',
      },
    ],
    links: [
      { rel: 'icon', href: logoUrl, type: 'image/svg+xml' },
      { rel: 'stylesheet', href: appCss },
    ],
  }),
  component: RootComponent,
  notFoundComponent: () => (
    <div className="mx-auto max-w-3xl p-6">
      <h1 className="text-xl font-semibold">Not found</h1>
      <p className="mt-2 text-sm">
        <Link to="/" className="underline">
          Back to the repo picker
        </Link>
      </p>
    </div>
  ),
});

function RootComponent() {
  return (
    // One glass for the whole app (doc/liquidglass-migration-plan.md phase 2):
    // hybrid reads as liquid on the dark theme and adapts in light.
    <GlassSurfaceProvider surface="hybrid">
      <RootLayout>
        <Outlet />
      </RootLayout>
    </GlassSurfaceProvider>
  );
}

function RootLayout({ children }: { children: React.ReactNode }) {
  const [queryClient] = useState(
    () =>
      new QueryClient({
        defaultOptions: {
          queries: {
            refetchOnWindowFocus: false,
            retry: 1,
          },
        },
      }),
  );
  const setOnline = useSetAtom(onlineAtom);

  useEffect(() => {
    const update = () => setOnline(navigator.onLine);
    update();
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }, [setOnline]);

  // The inline script sets data-theme before first paint; echoing the live
  // DOM value into the render output keeps hydration from flagging the
  // attribute the server HTML (correctly) lacks.
  const domTheme =
    typeof document !== 'undefined' ? document.documentElement.dataset.theme : undefined;

  // 100% client-side rendering: the server (and the first client pass, which
  // must match it) renders only the splash; the chrome and route tree mount
  // right after hydration. No app markup ever exists in served HTML, so
  // nothing can hydrate-mismatch.
  const [mounted, setMounted] = useState(false);
  const [mobile, setMobile] = useState(false);
  useEffect(() => {
    setMounted(true);
    setMobile(isMobileBrowser());
  }, []);

  return (
    <html lang="en" data-theme={domTheme}>
      <head>
        <HeadContent />
        <script dangerouslySetInnerHTML={{ __html: THEME_INIT_SCRIPT }} />
      </head>
      <body>
        <QueryClientProvider client={queryClient}>
          {!mounted ? (
            <div className="atrain-muted mx-auto mt-24 text-center text-sm">
              Loading atrain viewer…
            </div>
          ) : mobile ? (
            <MobileSorryPage />
          ) : (
          <div className="atrain-shell mx-auto flex min-h-screen flex-col gap-4 p-4 sm:p-6">
            <header className="flex flex-wrap items-center justify-between gap-3">
              <Link to="/" className="flex items-center gap-2 text-lg font-semibold tracking-tight">
                <img src={logoUrl} width="32" height="32" alt="" className="h-8 w-8" />
                atrain <span className="atrain-muted text-sm font-normal">web viewer</span>
              </Link>
              <div className="atrain-muted flex items-center gap-3 text-xs">
                <span className="hidden sm:inline">read-only · offline-first · shards cached in OPFS</span>
                <ThemeToggle />
                <a href={SITE_URL} className="underline" target="_blank" rel="noopener">
                  Website
                </a>
                <a href={REPO_URL} className="underline" target="_blank" rel="noopener">
                  GitHub
                </a>
              </div>
            </header>
            <main className="flex flex-1 flex-col gap-4">{children}</main>
            <GlassToaster />
            <footer className="atrain-muted flex flex-col items-center gap-1 pb-2 text-center text-xs">
              <span>
                © 2026 atrain contributors · MIT · data stays in your browser
              </span>
              <span className="flex items-center gap-3">
                <a href={REPO_URL} className="underline" target="_blank" rel="noopener">
                  GitHub
                </a>
                <a href={REPO_ISSUES_URL} className="underline" target="_blank" rel="noopener">
                  Issues
                </a>
                <a href={REPO_LICENSE_URL} className="underline" target="_blank" rel="noopener">
                  License
                </a>
                <a href={SITE_URL} className="underline" target="_blank" rel="noopener">
                  Website
                </a>
              </span>
            </footer>
          </div>
          )}
        </QueryClientProvider>
        <Scripts />
      </body>
    </html>
  );
}
