import { HeadContent, Outlet, createRootRoute } from '@tanstack/react-router';

/** Applies the resolved theme before first paint (no flash); same contract as
 *  the web viewer's ThemeToggle: stored mode light/dark/system (unset =
 *  system), data-theme always holds the resolved value, and system mode
 *  live-updates when the OS preference changes. */
const THEME_INIT_SCRIPT = `try{var t=localStorage.getItem('atrain-theme');if(t!=='light'&&t!=='dark')t='system';var r=function(m){return m==='system'?(window.matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'):m;};document.documentElement.dataset.theme=r(t);if(t==='system'){window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change',function(){document.documentElement.dataset.theme=r('system');});}}catch(e){}`;

const base = import.meta.env.BASE_URL;

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: 'utf-8' },
      { name: 'viewport', content: 'width=device-width, initial-scale=1' },
      { name: 'theme-color', content: '#080c14' },
    ],
    links: [
      { rel: 'icon', href: `${base}assets/logo.svg`, type: 'image/svg+xml' },
      { rel: 'stylesheet', href: `${base}assets/styles.css` },
    ],
  }),
  component: RootComponent,
});

function RootComponent() {
  return (
    <html lang="en">
      <head>
        <HeadContent />
        <script dangerouslySetInnerHTML={{ __html: THEME_INIT_SCRIPT }} />
      </head>
      <body>
        <Outlet />
        {/* Site chrome behaviour (theme cycle, sidebar, TOC, search) — one copy
            for every page instead of 22 duplicated script tags. */}
        <script src={`${base}assets/app.js`} defer />
      </body>
    </html>
  );
}