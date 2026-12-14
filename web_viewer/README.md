# atrain web viewer

Offline-first, read-only browser for `atrain/` archives hosted on public
GitHub repositories. See [`doc/web-app-plan.md`](../doc/web-app-plan.md).

## Stack

- TanStack Start (static export / SPA) + TanStack Query + Jotai
- Vite 8, TypeScript 7, Tailwind CSS v4, Glisse (liquid glass UI)
- wa-sqlite (vendored, built with `SQLITE_ENABLE_FTS5`) running over
  MemoryVFS; the DB file is persisted to OPFS
- `crates/atrain-wasm` decodes sealed zstd shards and projects query-DB rows

## Development

```sh
cd web_viewer
bash scripts/build-wasm.sh   # builds crates/atrain-wasm -> src/wasm/pkg
pnpm install
pnpm dev                     # served at /atrain/app/
pnpm test                    # vitest: golden projection + FTS5 + OPFS layer
pnpm typecheck
pnpm build
```

The production build is emitted to `web_viewer/dist/`.

## How it works

1. Enter `owner/repo` (or paste a GitHub URL) on the home page.
2. The app fetches `atrain/atrain.index.jsonl` / `atrain.sessions.jsonl` from
   `raw.githubusercontent.com` and shard files (resolving Git LFS pointers via
   `media.githubusercontent.com`). No GitHub API calls or auth are needed.
3. Shards are verified (blake3 `file_sha256`), cached in OPFS under
   `atrain-web/repos/<owner>__<repo>@<ref>/`, decoded by `atrain-wasm`, and
   projected into the schema-v1 SQLite query DB (including `parts_fts` FTS5).
4. The DB bytes are saved to OPFS (`query.db`). On later visits the archive
   opens locally with no network; "Check for updates" syncs new shards.
5. Views mirror the TUI: Dashboard, Sessions (filters + pagination), Session
   timeline (messages, parts, events), FTS5 Search, Stats. Keyboard `1`–`4`
   switch views; `j`/`k`/Enter navigate lists.

### Deviations / notes

- The CLI's `shards.uncompressed_bytes` is left at 0 by `atrain-core`; the
  web viewer records the true size. This is the only column-level difference
  from the CLI query DB (see `tests/golden.test.ts`).
- The web viewer does not create the CLI's `annotations` tables (read-only).
- SQLite runs in wasm linear memory via `MemoryVFS`; the entire per-repo DB
  is loaded in RAM while open. Shards in OPFS remain the durable source of
  truth and `query.db` is disposable/rebuildable.
- `wa-sqlite` is vendored in `vendor/wa-sqlite` because the npm prebuilt lacks
  FTS5; see its README for the rebuild command.
