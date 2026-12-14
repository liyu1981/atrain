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
import appCss from '~/styles/app.css?url';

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
    links: [{ rel: 'stylesheet', href: appCss }],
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
    <RootLayout>
      <Outlet />
    </RootLayout>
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

  return (
    <html lang="en">
      <head>
        <HeadContent />
      </head>
      <body>
        <QueryClientProvider client={queryClient}>
          <div className="atrain-shell mx-auto flex min-h-screen flex-col gap-4 p-4 sm:p-6">
            <header className="flex flex-wrap items-center justify-between gap-3">
              <Link to="/" className="flex items-center gap-2 text-lg font-semibold tracking-tight">
                <span
                  aria-hidden
                  className="inline-flex h-8 w-8 items-center justify-center rounded-xl bg-emerald-500/90 text-sm font-bold text-white shadow"
                >
                  at
                </span>
                atrain <span className="atrain-muted text-sm font-normal">web viewer</span>
              </Link>
              <span className="atrain-muted text-xs">
                read-only · offline-first · shards cached in OPFS
              </span>
            </header>
            <main className="flex flex-1 flex-col gap-4">{children}</main>
            <footer className="atrain-muted pb-2 text-center text-xs">
              atrain archive viewer · data stays in your browser
            </footer>
          </div>
        </QueryClientProvider>
        <Scripts />
      </body>
    </html>
  );
}
