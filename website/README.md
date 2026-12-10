# atrain documentation site

This directory contains the mdBook sources for <https://liyu1981.github.io/atrain/>.

## Preview locally

```bash
cargo install mdbook --locked   # once
mdbook serve website --open
```

## Build

```bash
mdbook build website
# output: website/book/
```

## Publishing

`.github/workflows/pages.yml` builds the site on every push to `master`/`main` and
deploys it with GitHub Pages. In the repository settings, set **Pages → Build and
deployment → Source** to **GitHub Actions** once.

## Editing

- Add pages under `src/` and list them in `src/SUMMARY.md`.
- Cross-page links use relative `.md` paths; mdBook rewrites them to `.html`.
- Theme overrides live in `theme/custom.css`.
- Keep command examples in sync with `atrain --help` and test them in a scratch
  archive.
- `site-url` in `book.toml` is `/atrain/`. Update it if the repository (and therefore
  the Pages URL path) changes.
