# Website generation plan (shared-architecture static site)

Status: B1–B3 implemented in `site/` (app skeleton, fragments, static
generation with body-parity verified); B4 cutover (workflow deploy swap,
deleting hand-written pages) pending.

The marketing/docs site is 22 hand-written HTML pages
(~7.7k lines) that duplicate the same `<head>`, theme init script, topbar, and
docs sidebar on every page. Any shared change (like the three-state theme
toggle) has to be edited 22 times. The web viewer already solves this with
TanStack Start: one root document (`__root.tsx` holds head + theme script),
routes as thin components, and `vite build` prerenders static HTML
(`spa.enabled` + `prerender.crawlLinks` in `web_viewer/vite.config.ts`). This
plan applies the same architecture to the website.

## 1. Target architecture

A new TanStack Start app in `site/` (peer of `web_viewer/`), prerendered to
static HTML and deployed at the Pages root `/atrain/`; the web viewer stays
untouched under `/atrain/app/`.

- `site/src/routes/__root.tsx` — shared document: fonts, styles.css, theme init
  script (single copy), meta defaults. Written once.
- `site/src/routes/_home.tsx` / `_docs.tsx` — layout routes carrying the
  topbar / docs sidebar chrome once each.
- Page bodies stay as HTML fragments (moved verbatim from the current pages'
  `<body>` content) under `site/src/pages/*.html`, imported with `?raw` and
  rendered inside the layout. No JSX rewrite of 7.7k lines, no `class=` →
  `className` churn, and `assets/app.js` keeps working unchanged because ids
  and classes are preserved.
- Per-route `head()` supplies title/description/canonical/og (extracted from
  the current pages' heads).
- `site/public/` holds `assets/` (css/js/logo/search index) verbatim.

## 2. URLs stay identical

Prerender output naming is normalized by a post-build step so
`/atrain/docs/<page>.html` keeps working exactly as today (subfolder
`index.html` outputs renamed to `<page>.html`, or asserted already correct).
`website/404.html`'s viewer deep-link shim is regenerated from a template in
`site/public/`. `llms.txt`, the search index, and all internal links are
unchanged.

## 3. Build & deploy

- `site` build: `pnpm --dir site build` → prerendered static HTML in
  `site/dist/client/`.
- `website/tools/build_search_index.py` output moves to `site/public/assets/`.
- `.github/workflows/pages.yml` builds `site/` and deploys `site/dist/client`
  as the site root, then stages the web viewer into `app/` as today
  (`web_viewer/scripts/deploy-site.sh` unchanged apart from its output dir).
- The hand-written `website/*.html` pages are deleted once the generated site
  is verified; `website/` becomes a generated artifact directory (gitignored)
  or disappears in favour of the workflow artifact.

## 4. Phases

- **B1 skeleton**: `site/` app (vite config mirroring the viewer's, root
  document, home + docs layouts), fragment extraction script that splits the
  current pages into body fragments + head metadata, proof pages (home + one
  docs page) prerender and diff-match the current bodies.
- **B2 migration**: all 22 pages migrated via the extraction script; docs
  sidebar/nav generated once from a route manifest.
- **B3 parity**: prerender every route; byte-compare each generated page body
  against the current page body; verify 404 shim, search index, and asset
  paths.
- **B4 cutover**: workflow deploys the generated site; delete hand-written
  pages; update DEV.md/README deploy notes.

## 5. Static generation (implementation note)

TanStack Start's built-in prerender crawler only follows `href`s starting
with `/` or `./`, and in SPA mode dedupes the mask page against the `/`
entry, so it cannot be trusted to emit one HTML file per docs URL. The
migration therefore generates static HTML with `site/tools/prerender.mjs`:
`vite build` produces the client bundle + node server; the script boots the
server in-process, fetches every URL in `src/pages.json`, injects the
per-page `<body>` attributes the stylesheet keys off, and writes the exact
deploy paths (`index.html`, `docs.html`, `docs/<page>.html`) into
`dist/site/`, alongside `dist/client/assets` and `public/`. Run via
`pnpm --dir site generate`. Internal hrefs are base-absolute (rewritten by
`tools/migrate.py`) so links and deep links work at any depth.

## 6. Risks

- Prerender output naming per route (mitigated by the post-build rename step).
- Docs pages contain inline `<script>`? None today beyond the head theme
  script, which moves to the root document.
- GitHub Pages caching of renamed URLs — acceptable; links are all first-party.
- The viewer's own pages are unaffected; its base path and 404 shim stay.