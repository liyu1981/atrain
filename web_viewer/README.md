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
pnpm install                 # also fetches + builds @liyu1981/reagent from GitHub
pnpm dev                     # served at /atrain/app/
pnpm test                    # vitest: golden projection + FTS5 + OPFS layer
pnpm typecheck
pnpm build
```

The production build is emitted to `web_viewer/dist/`.

## How it works

1. Enter `owner/repo` (or paste a GitHub URL) on the home page. A branch or
   tag can be named too — type `owner/repo@branch_a`, use a `…/tree/<ref>`
   URL, or check **custom branch** and type the name. The branch is resolved
   to its HEAD commit sha via the (unauthenticated) GitHub API, and the URL
   is rewritten to pin that sha; a branch that does not exist shows an error
   page. The human-readable origin (`github.com/owner/repo@branch_a`) is
   remembered in the cache meta and shown on the repo card and archive header.
2. The app fetches `atrain/atrain.index.jsonl` / `atrain.sessions.jsonl` from
   `raw.githubusercontent.com` and shard files (resolving Git LFS pointers via
   `media.githubusercontent.com`). Besides sha resolution, no GitHub API calls
   or auth are needed.
3. Shards are verified (blake3 `file_sha256`), cached in OPFS under
   `atrain-web/repos/<owner>__<repo>@<ref>/`, decoded by `atrain-wasm`, and
   projected into the schema-v1 SQLite query DB (including `parts_fts` FTS5).
4. The DB bytes are saved to OPFS (`query.db`). On later visits the archive
   opens locally with no network; "Check for updates" syncs new shards.
5. Views mirror the TUI: Dashboard, Sessions (filters + pagination), Session
   timeline (messages, parts, events), FTS5 Search, Stats. Keyboard `1`–`4`
   switch views; `j`/`k`/Enter navigate lists.
6. The last tab (Assistant) embeds [ReAgent](https://github.com/liyu1981/reagent):
   a browser-local AI agent chat (conversation tree + settings) whose keys
   and conversations stay on the device. ReAgent is consumed as a
   `github:liyu1981/reagent` dependency; bump it by updating the git URL (or
   tag) in `package.json` and re-running `pnpm install`. It
   is instructed (ReAgent's built-in `agent.systemPrompt` message is overridden
   from `src/app/assistantPrompt.ts`) to answer questions about the open
   archive with the read-only `atrain_*` WebMCP tools; it can be customized
   further in ReAgent's settings panel.
7. While an archive is open, its read-only surface is exposed to that agent
   as [WebMCP](https://webmachinelearning.github.io/webmcp/) tools on
   `document.modelContext` (W3C polyfill via `@w3c/webmcp-polyfill` where the
   browser lacks native support; ReAgent auto-detects them): `atrain_ls`,
   `atrain_search`, `atrain_show`, `atrain_stats`, `atrain_diff`,
   `atrain_annotations`. Mutating CLI features are not exposed. See
   `src/app/webmcp.ts`.
8. **Private repos are not supported.** A static, no-backend viewer cannot do
   them: every authenticated GitHub transport an archive needs hits a CORS
   wall in the browser (device-flow endpoints, the LFS batch endpoint, and
   raw/media hosts' rejection of `Authorization`). The full empirical findings
   and the conclusion — a hosted app or thin proxy server would be necessary —
   are in `doc/web-viewer-private-repo-plan.md`. The viewer is public-repos
   only. With a stored token the fetch layer switches transports: authenticated
   reads go through `api.github.com` (contents/blobs — raw.githubusercontent.com
   rejects CORS preflights with an `Authorization` header) and LFS blobs through
   the LFS batch API, whose pre-signed download actions need no auth header.
   Public reads stay on the raw/media hosts unchanged.

### Loading a local folder

Archives can also be loaded from a folder on the device instead of GitHub,
via the File System Access API (Chromium-only in v1; the forge flow remains
the universal path). Design: [`doc/local-repo-plan.md`](../doc/local-repo-plan.md),
spike harness + findings: [`doc/local-repo-spike.md`](../doc/local-repo-spike.md).

- **Open local folder…** on the home page picks the folder, validates it
  (`atrain/atrain.index.jsonl` must exist), and registers the handle in an
  IndexedDB registry. The folder's identity is a minted uid — the leaf name is
  display-only, so two folders named `repo` never collide, and re-picking a
  known folder reuses its uid (`isSameEntry`).
- The viewer opens at `/r?repo=folder/<uid>`; **Load from folder** (a user
  gesture, which the browser's read-permission prompt needs) copies the
  catalogs and shards into the same OPFS cache the forge flow uses, then
  projects them exactly like a GitHub sync. Nothing is uploaded anywhere.
- Cached folder archives open fully offline. **Resync** re-reads the folder:
  new shards are copied in, and shards whose file hash changed on disk are
  re-copied and re-projected (the only source that can mutate under the cache).
- Evicting a folder cache keeps the registry entry, so the home page lists it
  under **Local folders (not cached)** with a **Re-open** button.
- The header's copy button copies `folder/<name>@<branch>` — the File System
  Access API deliberately exposes no absolute paths, so that is the best
  location string available (the toast says what was copied).
- Edges: a revoked permission or a moved/renamed folder surfaces a
  re-pick-the-folder message; a nearly-full OPFS warns before copying and a
  quota failure says to evict a cache; shard files that are still Git LFS
  pointers fail loudly with a `git lfs pull` hint; browsers without
  `showDirectoryPicker` get a switch-browser notice.

### Deviations / notes

- The CLI's `shards.uncompressed_bytes` is left at 0 by `atrain-core`; the
  web viewer records the true size. This is the only column-level difference
  from the CLI query DB (see `tests/golden.test.ts`).
- The web viewer does not create the CLI's `annotations` tables (read-only).
- Branch selection pins a commit sha, never a mutable branch name: the cache
  key is always `…@<sha>`. A branch-initiated cache records a display-only
  `source` label; its **Update** button then follows that branch's head
  instead of the default branch.
- SQLite runs in wasm linear memory via `MemoryVFS`; the entire per-repo DB
  is loaded in RAM while open. Shards in OPFS remain the durable source of
  truth and `query.db` is disposable/rebuildable.
- `wa-sqlite` is vendored in `vendor/wa-sqlite` because the npm prebuilt lacks
  FTS5; see its README for the rebuild command.

### Internationalization

The viewer is client-side only (doc/i18n-plan.md, wave B): strings live in
bundled TS catalogs (`src/i18n/en.ts` is the source of truth, `zh.ts` mirrors
it key-for-key), react-i18next renders them, and the locale is chosen at
runtime — localStorage → `navigator.language` → English. The topbar language
switcher persists the choice and updates `<html lang>`; an inline pre-paint
script sets `lang` before first render so the chrome starts in the right
language (a brief flash on locale change is accepted — no gating).

- **Fallback**: every locale falls back to English. `zh-Hant` deliberately
  does NOT fall back to `zh` (a Traditional reader never sees Simplified
  copy) — it has its own catalog.
- **Locales**: `en`, `zh` (Simplified), `zh-Hant` (Traditional), `ja`, `ko`,
  `pt`, `es`, `fr`, `de`, `ru`, `sv`, `da`, `no`, `fi`, `is`. Browser detection
  maps `zh-TW`/`zh-HK`/`zh-Hant*` → `zh-Hant` and `zh`/`zh-Hans`/`zh-CN` → `zh`;
  `nb`/`nn`/`no` → `no` (the Bokmål catalog).
- **Adding a locale**: add a catalog module next to `en.ts`/`zh.ts`, register
  it in `src/i18n/index.ts` (`LOCALES`, resources, `isLocale`, labels), and
  extend `LANG_INIT_SCRIPT` if the detection regex needs it. The locale set
  stays a config list — adding a locale is data, not architecture.
- **Parity**: `tests/i18n.test.ts` fails when a key exists in one catalog but
  not the other, or when a `zh` value is empty. Plurals use i18next
  `_one`/`_other` suffixes; `zh` defines both even though it has one form.
- **Never translated**: file paths, shard ids, repo refs, code samples, CLI
  command lines, media type names, and the vendored liquid-glass kit.
- Dates/numbers in `src/utils/format.ts` pass the active locale into `Intl`,
  so timestamps and counts follow the chosen language.
- Known gap: the sync engine's phase labels (`src/sync/*.ts`, emitted from
  non-React modules) are still English.
