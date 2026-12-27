# i18n plan — website + web viewer

Status: website Astro routing, deploy integration, hreflang sitemap, locale
switcher, 404 routing, and per-locale search indexes are implemented in
`site/`. Chrome catalogs and full page bodies ship for `en` and `zh`. Wave 2
(`zh-Hant`, `ja`, `ko`) is landed: chrome catalogs for all three (parity-
clean), complete `zh-Hant` page bodies (OpenCC s2tw conversion + TW
terminology), complete `ja` page bodies (all 21 pages), and complete `ko`
page bodies (all 21 pages). Wave 3 (`pt`, `es`) is landed: chrome catalogs
(parity-clean), complete page bodies (all 21 pages), meta overrides, and TOC
fragments. Wave 4 (`fr`, `de`, `ru`) is landed: chrome catalogs (parity-
clean), complete page bodies (all 21 pages each), meta overrides, and TOC
fragments; wave 5 (`sv`, `da`, `no`, `fi`, `is`) is landed: chrome catalogs,
complete page bodies (all 21 pages each), meta overrides, and TOC fragments; all 15 locales have parity-checked catalogs (77 keys each) and build-green.
The web viewer work in Part B is implemented for waves 1–5
(`en` + `zh` + `zh-Hant` + `ja` + `ko` + `pt` + `es` + `fr` + `de` + `ru` +
`sv` + `da` + `no` + `fi` + `is`): react-i18next foundation, chrome/views/
components extracted to `t()`, `Intl` locale wiring, parity + landmark tests,
and a README section. All fifteen viewer locales ship as bundled catalogs;
the website still falls back to English for locales without a catalog.

- **Website** (`site/`, Astro static output, GitHub Pages): locale-prefixed
  routes and static translation catalogs (Part A).
- **Web viewer** (`web_viewer/`, React 19 + TanStack Start): decided —
  **react-i18next** (Part B).

Out of scope: the atrain CLI (Rust) and `atrain-core` message strings, the
vendored liquid-glass engine/shaders (customise via props only), ReAgent's
own UI strings (upstream dependency).

## 1. Shared decisions

- **Locales** (confirmed 2026-12-26; `en` source of truth + 14 targets):

  | Code | Language | Code | Language |
  |---|---|---|---|
  | `en` | English (default, root URLs) | `fr` | French |
  | `zh` | Chinese (Simplified) | `de` | German |
  | `zh-Hant` | Chinese (Traditional; TW/HK/MO) | `ru` | Russian |
  | `ja` | Japanese | `sv` | Swedish |
  | `ko` | Korean | `da` | Danish |
  | `pt` | Portuguese (Brazilian) | `no` | Norwegian (Bokmål) |
  | `es` | Spanish (Latin-American) | `fi` | Finnish |
  | `is` | Icelandic (lowest priority — drop candidate) | | |

  Fallback: every locale → `en`; notably `zh-Hant` must NOT fall back to
  `zh` (a Traditional reader never sees Simplified copy). Plain codes keep
  URLs short (`/atrain/pt/…`); region-qualified variants (`pt-BR`, `es-419`,
  `zh-TW`) are the alternative if variants must be distinguished later. The
  locale set stays a config list; adding a locale is data, not architecture.
- **URL strategy differs by surface, deliberately**:
  - Website: locale-prefixed **paths** (`/atrain/zh/docs/…`) — the docs are
    SEO content; crawlers need per-locale URLs and `hreflang` alternates.
  - Web viewer: **client-side only** (localStorage + browser detection). The
    viewer is an app behind `/atrain/app/`, not SEO content; path locales
    would double the route tree for zero benefit.
- **Translation workflow**: English strings live in code/catalogs; website
  catalogs live in `site/src/i18n/<locale>.json` and translated page bodies in
  `site/src/content/bodies/<locale>/`. A CI parity check (missing/extra keys) runs per
  surface, per locale. With fourteen non-English locales, the translation
  passes (A3, B5) run in waves, each shipping independently: **W1** `zh` →
  **W2** `zh-Hant`, `ja`, `ko` → **W3** `pt`, `es` → **W4** `fr`, `de`,
  `ru` → **W5** `sv`, `da`, `no`, `fi`, `is`.
- **What is never translated**: file paths, shard ids, repo refs, code
  samples, CLI command lines, media type names, and the liquid-glass kit's
  internals.
- Naming: i18n resources are plain JSON (website) / TS modules (viewer);
  keys are `section.element` style, lowercased, e.g. `home.load_button`.

## 2. Part A — website

### 2.1 Current state

- Astro in `site/` builds the marketing page, docs, and 15 locale-prefixed
  static trees. English remains at the root. `pages.yml` builds the viewer,
  stages it under `/app/`, then deploys `site/dist/`.
- Shared Astro layouts/components own the chrome. English and Chinese catalog
  strings are parity-checked; other locales currently use English fallback.
- `website/tools/build-spec-page.mjs` generates the normative English spec
  fragment consumed by Astro and the downloadable Markdown. It also keeps the
  legacy HTML sources in sync while those sources remain in the repo.
- Search indexes are generated from each rendered locale tree into
  `assets/<locale>/search-index.js` (English uses `assets/search-index.js`).
- Locale pages emit canonical URLs, `hreflang` alternates, and locale-specific
  `og:locale`; the sitemap includes each generated locale route. The spec is
  English-only and the 404 is emitted in every locale tree.

### 2.2 Options considered

| Option | What it is | Pros | Cons |
|---|---|---|---|
| **A1. Astro** (recommended) | Migrate pages to an Astro app; built-in `i18n` config (default locale, locale-prefixed routes, `hreflang`), content collections for docs, static output packaged exactly like today. | First-class i18n routing for static sites; fixes the chrome duplication (components + layouts) that motivated `site/`; docs can stay HTML fragments initially via `.astro` passthrough pages; zero-JS default keeps current perf. | One-time migration of 22 pages; new framework in repo; team must learn Astro conventions. |
| **A2. Revive TanStack Start `site/` + react-i18next** | Rebuild the deleted `site/` app (plan B1–B3 existed) and add react-i18next there. | One i18n library across the repo; the generation plan's architecture is already designed. | That experiment was deleted as unused — reviving it is a bigger bet; i18n routing is manual (no built-in like Astro); prerender + runtime locale detection needs the same care as the viewer. |
| **A3. Keep hand-written HTML + codegen** | Add `data-i18n` attributes + JSON catalogs; a Node script emits `/<locale>/` trees (string replacement, link rewriting, hreflang injection). | No framework; smallest diff to current pages; fits the existing no-build posture. | The chrome duplication multiplies by locale count — exactly the problem `site/` was meant to solve; codegen over hand-written HTML is brittle; DIY hreflang/sitemap/switcher. |
| **A4. Docs frameworks** (VitePress / Docusaurus / Hugo) | Replace the site with a docs-first framework with built-in i18n. | Mature i18n; docs sidebar/pager/search come free. | Imposes Vue (VitePress) / heavy React docs theme (Docusaurus) / Go templates (Hugo) on the custom marketing page; the landing page is the hardest to fit. |
| **A5. Runtime-only client i18n** | One set of URLs; swap text nodes in the browser. | No build changes at all. | Non-default locales invisible to crawlers, flash of English, no `hreflang`; rejected — the docs are SEO content. |

**Decision: A1 (Astro)** — confirmed 2026-12-26. Locale-prefixed routing,
`hreflang`, and per-locale static output are configuration rather than code,
and the migration simultaneously removes the duplicated-chrome problem that
already sank one site refactor.

### 2.3 URL & SEO design (applies to whichever option)

- English stays at the root (`/atrain/`, `/atrain/docs/…`) — no redirect or
  canonical churn for existing links. Chinese lives under `/atrain/zh/…`
  (Astro: `prefixDefaultLocale: false`).
- Every page emits `hreflang` alternates for all 15 locales (`x-default` →
  en) and a per-locale `og:locale`.
- Language switcher in the topbar on every page: links to the mirrored URL
  (not a client-side swap), preserving the current path and query.
- `sitemap.xml` gains `hreflang` alternates for every locale; `llms.txt`
  stays English-only in v1 (localized variants later if asked).
- `404.html` duplicated per locale tree with translated copy.

### 2.4 Content specifics

- The 22 docs pages are the bulk. Under A1 they become Astro pages; the
  bodies can start as verbatim HTML fragments (the same `?raw`-import trick
  the `site/` plan used) before any Markdown migration.
- `spec/atrain-spec.md` → `docs/atrain-spec.html`: the generated spec page
  stays **English-only** (the spec is normative — confirmed 2026-12-26);
  localized docs trees link to it. A spec translation is a later, separate
  effort. `build-spec-page.mjs` must emit the page into the English tree and
  be re-pointed at the new layout.
- Search index: run `build_search_index.py` per locale tree (it reads page
  HTML), producing `assets/search-index.js` + `assets/<locale>/search-index.js`;
  the search UI picks the index by locale. **Decision: full per-locale index
  (no v1 shortcut)** — confirmed 2026-12-26. Machine-translated docs text is
  indexed as-is; only pages whose translation lands get real localized hits
  until the wave completes.
- Marketing page (`index.html`) screenshots/OG image are locale-neutral and
  reused; only captions/buttons translate.

### 2.5 Phases (website)

- **A0. Decision + spike** (½ day): confirm A1 vs A3 and the locale set
  (en+zh assumed). Spike: Astro app with `i18n` config, one docs page +
  home page migrated, `/zh/` tree emitted with hreflang, deployed to a Pages
  preview branch. Exit: the team sees real output before committing to the
  migration.
- **A1. App skeleton**: full Astro app mirroring `website/` output paths;
  topbar/sidebar/pager as shared components; verbatim page bodies;
  `pages.yml` builds and deploys `site/dist/` with URL normalization.
- **A2. i18n wiring**: locale routing, the locale trees, switcher, hreflang,
  sitemap alternates, per-locale search index; spec page English-only with
  `build-spec-page.mjs` re-pointed.
- **A3. Translation pass**: English and Chinese chrome catalogs and all Chinese
  page bodies are in place. Wave 2 landed `zh-Hant` (complete bodies), `ja`
  (complete bodies — all 21 pages), and `ko` (complete bodies — all 21 pages);
  wave 3 landed `pt` and `es` (complete bodies — all 21 pages each, plus
  meta overrides and TOC fragments); wave 4 landed `fr`, `de`, and `ru`
  (complete bodies — all 21 pages each, plus meta overrides and TOC fragments,
  with sidebar labels aligned to the translated page headings); wave 5 still
  needs translation and review. The parity check covers every locale catalog
  that has landed.
- **A4. Cutover**: Pages now deploys Astro output. Removing the legacy HTML
  sources remains pending because the spec generator still uses them for
  synchronization and as a shell template.

## 3. Part B — web viewer (react-i18next)

### 3.1 Current state (facts)

- React 19 + TanStack Start (prerendered static + SPA), Vite 8, TS 7,
  Tailwind 4. No i18n dependency; no `lang` handling beyond the document.
- User-facing strings live in ~8 route/view files (`routes/index.tsx`,
  `routes/r.tsx`, `views/{Timeline,Search,Commits,Stats,SessionViewer,
  ReAgentView}.tsx`) plus shared components (`States.tsx` error/loading
  panels, `SessionList.tsx`, `PartView.tsx`, `ThemeToggle.tsx`, dialog and
  toast copy in `r.tsx`).
- The liquid-glass kit is vendored: kit strings are customised via props
  (e.g. `GlassToaster` `labels`), never by editing the kit.

### 3.2 Dependencies & initialisation

- `i18next` + `react-i18next` (+ optionally
  `i18next-browser-languagedetector`; a hand-rolled detector is also fine —
  decide in phase B0, prefer fewer deps).
- `src/i18n/index.ts`: initialise i18next **synchronously** with resources
  imported as TS modules (bundled, no runtime fetch — keeps the static
  prerender and offline behaviour intact). `initReactI18next` +
  `react-i18next` hook everywhere; no HOCs.
- Resources: `src/i18n/locales/en/*.json` + `.../zh/*.json`, namespaced:
  `common` (buttons, units, "Copied", errors), `home`, `header`, `tabs`,
  `timeline`, `search`, `stats`, `sessions`, `commits`, `assistant`.
  TS modules typed against the `en` catalog so keys are compile-checked.

### 3.3 Locale detection & switcher

- Resolution order: `localStorage['atrain-lang']` → `navigator.language`
  mapped to the nearest supported locale (`zh-HK`/`zh-TW`/`zh-Hant` →
  `zh-Hant`; anything unsupported → `en`) → `'en'`.
- Pre-paint: an inline script in `__root.tsx` (next to `THEME_INIT_SCRIPT`)
  sets `document.documentElement.lang` from localStorage/detected locale so
  the `<html lang>` attribute and any CSS hooks are right before first
  paint.
- Switcher: a small select/menu in the root topbar ( beside `ThemeToggle`),
  persisted to localStorage; changing it calls `i18n.changeLanguage` and
  re-renders without a reload.
- **Prerender/hydration**: prerendered HTML is English (default). A non-`en`
  browser sees English for the hydration tick, then the client renders in its
  locale. Because init is synchronous with bundled resources, the first
  client render is already correct; the mismatch window is one hydration
  pass. **Decision: accept this flash — the simplest method** (confirmed
  2026-12-26); no first-paint gating. The B0 spike only verifies the swap
  produces no React hydration *errors*.

### 3.4 Extraction strategy

Manual extraction, view by view (a scanner like `i18next-scanner` is an
option for the mechanical pass, but JSX conditionals/interpolations make
manual review necessary anyway):

- **B2 chrome**: `__root.tsx` (topbar, footer), `routes/index.tsx` (home:
  headings, form labels/placeholder, notices, OPFS warning, cached-repo
  cards incl. the new local-folder copy), `routes/r.tsx` (header, tabs,
  buttons' aria-labels/titles, sync banner, dialogs, toasts, error panels).
- **B3 views**: `TimelineView`, `SearchView`, `CommitsView`, `StatsView`,
  `SessionViewer`, `ReAgentView` wrapper copy (ReAgent's own strings are
  upstream — leave them).
- **B4 components**: `States.tsx`, `SessionList.tsx`, `PartView.tsx`,
  `ThemeToggle.tsx`, `Picker.tsx`, lightbox captions.
- Plurals/interpolation via i18next built-ins (`{{count}}`, `_plural`);
  numbers/dates keep using `utils/format` but pass the active locale into
  `Intl` calls where currently hard-coded (`toLocaleString()` without a
  locale picks the browser's — make it explicit via the i18n locale).
- Never translate: paths, ids, refs, code blocks, media types.

### 3.5 Tests & CI

- Vitest setup initialises the i18n instance once (`en`) so existing tests
  (which assert English copy in places) keep passing untouched.
- New smoke test: switch to `zh`, assert a few landmark strings render.
- CI parity script (viewer): every key in `en` exists in `zh` and vice
  versa; fails the build otherwise. Same script shape for the website
  catalogs under Part A.

### 3.6 Phases (web viewer)

- **B0. Spike** (½ day): add deps, `src/i18n` init, inline pre-paint script,
  topbar switcher, migrate one small view (e.g. `CommitsView` header) end to
  end; verify prerender + that the locale swap raises no hydration errors
  (flash is accepted, no gating), and `pnpm build`. Exit: decide the
detector library (hand-rolled vs `i18next-browser-languagedetector`).
- **B1. Infrastructure**: namespaces, typed keys, detection, switcher
  polish, vitest setup, parity CI script.
- **B2. Chrome extraction**: root/home/`r.tsx`.
- **B3. View extraction**: the six views.
- **B4. Component extraction** + `Intl` locale wiring in `utils/format`.
- **B5. Translation pass**: wave 1 (`zh`) catalogs drafted, reviewed, manual
  QA of each view (light/dark, mobile width); waves 2–5 follow the W1–W5
  order.
- **B6. Docs**: README section; note in `doc/` if a viewer i18n README is
  wanted.

## 4. Open questions — resolved (2026-12-26)

1. **Website framework**: **Astro (A1)** — confirmed.
2. **Locale set**: 15 locales — `en`, `zh`, `zh-Hant`, `ja`, `ko`, `pt`,
   `es`, `fr`, `de`, `sv`, `da`, `no`, `fi`, `is`, `ru` — confirmed
   2026-12-26 (author added Traditional Chinese, French, German, the Nordic
   set, and Russian).
3. **Search index**: full **per-locale** index — confirmed.
4. **Spec page**: **English-only** — confirmed.
5. **Viewer hydration**: **simplest method** — accept the one-tick English
   flash, no first-paint gating — confirmed.
6. **Switcher placement**: **topbar only** — confirmed.

## 5. Risks

- **Astro migration is the long pole** on the website; mitigate with A0's
  preview-branch spike and verbatim HTML fragment bodies (no rewrite of
  prose during migration).
- **Hydration mismatch** in the viewer: mitigated by synchronous init with
  bundled resources; spike verifies before any gating complexity is added.
- **Translation drift**: catalogs are code, reviewed in PRs; the parity CI
  check plus "English is the source of truth" keeps the fourteen target
  locales from silently rotting. New English strings added after launch need
  a catalog entry — the parity check catches the omission. With 15 locales
  the review load is the real cost; the W1–W5 wave order keeps each PR
  reviewable, and un-wave'd locales simply render English via the fallback
  chain until their catalog lands.
- **Kit strings**: liquid-glass components with hard-coded labels must be
  customised via props only; if a needed string is not prop-exposed, that is
  a kit limitation to record, not a kit edit.
