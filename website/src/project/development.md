# Development

atrain is a Rust workspace. The archive and query logic live in `atrain-core`; the
`atrain` binary (CLI + TUI) lives in `atrain-cli`.

## Layout

```text
crates/atrain-core/   # archive, staging, query, adapters, ingest, redaction, git
crates/atrain-cli/    # `atrain` binary: clap commands and the ratatui TUI
atrain.toml           # committed manifest template
fixtures/             # anonymized/synthetic test inputs
doc/                  # design and execution plans
website/              # this documentation site (mdBook)
scripts/              # release helper
.atrain/              # local-only state (gitignored)
```

## Build and test

```bash
cargo build
cargo test --all
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
```

CI runs the format, clippy, and test checks on Linux, macOS, and Windows, with LFS
smudge disabled so code builds stay small.

## Try a local archive

```bash
cargo build --release --bin atrain
./target/release/atrain init --repo /tmp/atrain-dev
./target/release/atrain stage-synthetics --repo /tmp/atrain-dev --sessions 3
./target/release/atrain seal --repo /tmp/atrain-dev
./target/release/atrain query rebuild --repo /tmp/atrain-dev
./target/release/atrain ls --repo /tmp/atrain-dev
```

Use `--json` to assert on command output in tests and scripts.

## Documentation site

The site is built with [mdBook](https://rust-lang.github.io/mdBook/). Sources live in
`website/src/`, theme overrides in `website/theme/`, and the build output goes to
`website/book/` (gitignored).

Install mdBook once:

```bash
cargo install mdbook --locked
# or, if you use cargo-binstall:
# cargo binstall mdbook
```

Preview locally:

```bash
mdbook serve website --open
```

Build once:

```bash
mdbook build website
```

The GitHub Actions workflow `.github/workflows/pages.yml` builds the site on every push
to `master`/`main` and deploys it to GitHub Pages. Enable **Settings → Pages → Build and
deployment → Source: GitHub Actions** once in the repository settings.

### Writing docs

- Add a page under `website/src/` and link it from `website/src/SUMMARY.md`.
- Use relative links between pages (`.md` files; mdBook rewrites them to `.html`).
- Keep commands copy-pasteable and consistent with `atrain --help`.
- Test code examples in a scratch archive before committing them.
- The site is published at the project Pages URL; `site-url` in `website/book.toml`
  must match the repository path (`/atrain/` for a project page).

## Design documents

The repository keeps its design and execution plans in `doc/`:

- `doc/plan.md` — architecture, data model, storage decisions.
- `doc/execution-plan.md` — phases, tasks, gates.
- `doc/decisions.md` — locked v1 decisions and deferred items.
- `doc/research-notes.md` — observed source formats and measurements.

Read those before changing archive format, hashing, or storage behavior.

## Contributing

- Keep the archive append-only; never rewrite a committed shard.
- Add tests for behavior changes, especially around hashing, sealing, redaction, and
  query rebuilds.
- Run the full check set before opening a pull request:

  ```bash
  cargo fmt --all -- --check
  cargo clippy --all-targets --all-features -- -D warnings
  cargo test --all
  mdbook build website
  ```

- Do not commit anything under `.atrain/`.
- Do not create commits on someone else's behalf without being asked.
