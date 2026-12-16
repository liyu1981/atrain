import { tanstackStart } from '@tanstack/react-start/plugin/vite';
import { defineConfig } from 'vite';
import viteReact from '@vitejs/plugin-react';

// The marketing site is served from GitHub Pages at /atrain/ (site root),
// with the web viewer staged under /atrain/app/ (see deploy-site.sh).
// Same architecture as web_viewer: SPA mode + prerendered static HTML.
export default defineConfig({
  base: process.env.ATRAIN_SITE_BASE ?? '/atrain/',
  resolve: { tsconfigPaths: true },
  plugins: [
    tanstackStart({
      spa: {
        enabled: true,
        prerender: {
          enabled: true,
          crawlLinks: true,
          autoSubfolderIndex: true,
          retryCount: 0,
        },
      },
      // Fail the build when a page cannot be prerendered: a Pages deploy
      // without index.html is a broken deploy.
      prerender: { failOnError: true },
    }),
    viteReact(),
  ],
});