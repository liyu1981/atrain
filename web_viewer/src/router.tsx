import { createRouter } from '@tanstack/react-router';
import { routeTree } from './routeTree.gen';

const basepath = import.meta.env.BASE_URL.replace(/\/$/, '') || '/';

export function getRouter() {
  // GitHub Pages serves the site 404.html for unknown paths under the app
  // base; its shim bounces deep links here with ?redirect=<original URL>.
  // Restore the URL before the router boots so path-based deep links resolve.
  if (typeof window !== 'undefined') {
    const redirect = new URLSearchParams(window.location.search).get('redirect');
    if (redirect) window.history.replaceState(null, '', redirect);
  }
  return createRouter({
    routeTree,
    basepath,
    defaultPreload: 'intent',
    scrollRestoration: true,
  });
}

declare module '@tanstack/react-router' {
  interface Register {
    router: ReturnType<typeof getRouter>;
  }
}
