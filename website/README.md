# atrain website

The documentation site is plain static HTML, CSS, and JavaScript. There is no build
step, no framework, and no generated content.

```text
website/
├── index.html      landing page
├── docs.html       all documentation in one page
├── 404.html        not-found page
└── assets/
    ├── styles.css  site and docs styling
    ├── app.js      theme, mobile nav, search, TOC, copy buttons
    ├── pygments.css syntax highlighting
    └── logo.svg    favicon and brand mark
```

## Preview locally

```bash
python3 -m http.server -d website 8000
# open http://localhost:8000/
```

## Editing

- **Landing page** — edit `index.html`.
- **Docs** — edit `docs.html`. Each topic is an `<article class="doc-article" id="...">`
  with a matching link in the sidebar. Headings use `id`s so the table of contents and
  search can link to them.
- **Styles** — edit `assets/styles.css`. Theme colors are CSS variables at the top;
  the light theme is the `[data-theme="light"]` block.
- **Behavior** — edit `assets/app.js`. Search works against the rendered page, so new
  articles are searchable automatically.
- **Code highlighting** — `assets/pygments.css` is a Pygments `one-dark` stylesheet.
  Regenerate it only if you change the code theme.

## Publishing

`.github/workflows/pages.yml` uploads `website/` directly to GitHub Pages on every push
to `master`/`main`. In the repository settings, set **Pages → Build and deployment →
Source** to **GitHub Actions** once.

The published site is <https://liyu1981.github.io/atrain/>.
