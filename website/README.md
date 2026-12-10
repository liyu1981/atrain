# atrain website

The documentation site is plain static HTML, CSS, and JavaScript. There is no build
step and no framework; the only generated file is the search index, which a small
script rebuilds from the docs pages.

```text
website/
├── index.html              landing page
├── docs.html               documentation index (one card per topic)
├── 404.html                not-found page
├── docs/                   one page per documentation topic
│   ├── installation.html
│   ├── quick-start.html
│   └── …                   (filename matches the page id used in links)
├── tools/
│   └── build_search_index.py  regenerates assets/search-index.js
└── assets/
    ├── styles.css          site and docs styling
    ├── app.js              theme, mobile nav, search, TOC, copy buttons
    ├── search-index.js     generated full-text search index
    ├── pygments.css        syntax highlighting
    └── logo.svg            favicon and brand mark
```

## Preview locally

```bash
python3 -m http.server -d website 8000
# open http://localhost:8000/
```

## Editing

- **Landing page** — edit `index.html`.
- **Docs index** — edit `docs.html`. Each topic is a `.doc-card` link plus an entry in
  the sidebar; keep the sidebar in sync with the pages in `docs/`.
- **Docs pages** — edit the matching file in `docs/`. Every page carries the same shell
  (topbar, sidebar, breadcrumbs, pager, footer, search dialog); when you add a page,
  copy an existing one, change the `<article class="doc-article" id="...">` content, and
  add links in the sidebar, the docs index, and the pager of the neighbouring pages.
  Headings use `id`s so the table of contents and search can link to them.
- **Search index** — after adding or editing docs pages, run
  `python3 tools/build_search_index.py` from `website/` to regenerate
  `assets/search-index.js`. Do not edit that file by hand.
- **Styles** — edit `assets/styles.css`. Theme colors are CSS variables at the top;
  the light theme is the `[data-theme="light"]` block.
- **Behavior** — edit `assets/app.js`. Search runs against the generated index, so it
  covers every docs page from anywhere on the site.
- **Code highlighting** — `assets/pygments.css` is a Pygments `one-dark` stylesheet.
  Regenerate it only if you change the code theme.

## Publishing

`.github/workflows/pages.yml` uploads `website/` directly to GitHub Pages on every push
to `master`/`main`. In the repository settings, set **Pages → Build and deployment →
Source** to **GitHub Actions** once.

The published site is <https://liyu1981.github.io/atrain/>.
