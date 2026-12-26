// Astro config for the atrain marketing site + docs.
//
// Locale routing is handled explicitly by the catch-all route
// (src/pages/[...path].astro) via getStaticPaths, which prerenders every
// (locale, page) pair. We intentionally do NOT use Astro's i18n middleware:
// this is a fully static GitHub Pages site, so every locale variant must be a
// real file on disk, not a request-time rewrite.
//
// `build.format: 'directory'` + scripts/normalize-urls.mjs (post-build) keeps the
// historical `.html` URLs (/docs/installation.html) while leaving locale roots as
// directories (/zh/). `trailingSlash: 'never'` avoids duplicate /x and /x/ URLs.
import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://liyu1981.github.io',
  base: '/atrain',
  trailingSlash: 'never',
  build: { format: 'directory' },
});