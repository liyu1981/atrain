# Atrain Web Viewer — Plan

Status: **phases 0–5 implemented** in `crates/atrain-wasm` + `web_viewer/` (2026-12-15); phase 6 (Pages deploy) outstanding. Date: 2026-05-18.
Open questions §10 answered 2026-05-18; GitHub CORS empirically verified the
same day (§5). Decisions are recorded in §10; lock them into
`doc/decisions.md` when Phase 0 closes.

## 1. Goal

A read-only web app that lets anyone browse the `atrain/` archive data of any
open GitHub project, with the same information the `atrain` TUI exposes — but
read-only, offline-first, and hostable entirely on GitHub Pages.

### Target experience

1. User opens the site (GitHub Pages) and pastes/enters a GitHub repo URL
   (e.g. `owner/repo`) that contains an `atrain/` archive folder.
2. The app fetches the archive metadata (`atrain.toml`, catalogs,
   `atrain.index.jsonl`, `atrain.sessions.jsonl`) and downloads shard/media
   files into the browser's **OPFS** (Origin Private File System), building the
   same query projection SQLite DB the CLI builds with `atrain query rebuild`.
3. Afterwards the archive is browsable fully offline (reload with no network):
   the DB and shards live in OPFS and are served from there.
4. Read-only views mirroring the TUI's four tabs:
   - **Dashboard** — archive status: repo, shard count, session count, date
     range, token/cost totals (from catalogs + `query_meta`).
   - **Sessions** — browsable/paginated session list (newest first), with
     filter by source/project/agent/model, mirroring `atrain ls`.
   - **Session detail** — one session's timeline: messages, parts (text,
     tool calls, reasoning), event stream, mirroring `atrain show`.
   - **Search & Stats** — FTS search over message/part text; token & cost
     aggregates, mirroring `atrain query search` and the TUI Stats view.
5. Multiple repos can be cached side-by-side (one OPFS "volume" per repo).

### Non-goals (v1)

- No writes of any kind back to GitHub; no ingest/stage/seal in the browser.
- No auth/private repos (unauthenticated GitHub API + public LFS only; an
  optional per-repo PAT input is a stretch goal, never stored server-side).
- No live tailing / incremental sync beyond "re-check catalogs for new shards".
- No mobile-specific UX (responsive layout is a nice-to-have, not a goal).

## 2. Architecture overview

```
GitHub repo (owner/repo)
  atrain.toml, atrain/sessions/index (jsonl catalogs), shards/*.zst (LFS), media/
        │  fetch (REST API + raw/LFS resolve, ETag cache)
        ▼
Sync worker (TS) ──decode (wasm: zstd + canonical record parse)──► wa-sqlite
        │                                                            │
        ▼                                                            ▼
   OPFS files (shards, catalogs, blobs)                  query.db (SQLite, FTS5)
        └──────────── both read by UI via ─────────────► wa-sqlite (OPFS-backed)
                                                            │
TanStack Start (static export) + TanStack Query + Jotai + Tailwind + Glisse
        deployed as static bundle to GitHub Pages (Actions)
```

Key principle: **the projection pipeline is the only logic we port.** The web
app never ingests raw session files; it consumes exactly what the CLI's
`atrain query rebuild` consumes (sealed shards + catalogs) and produces
exactly the schema v1 query DB (`query_meta`, `shards`, `sessions`,
`session_events`, `messages`, `parts` — see `crates/atrain-core/src/query.rs`).

## 3. Core-logic reuse via WASM (item 3)

### Strategy: a dedicated `crates/atrain-wasm` crate

Compile a thin crate to `wasm32-unknown-unknown` exposing only the pieces the
web app needs, with the heavy/IO-bound parts excluded:

| Capability | Source today | WASM story |
|---|---|---|
| zstd shard decompression | `zstd` crate in `atrain-core` | Pure-Rust `zstd` compiles to wasm fine. ✅ |
| Canonical record decode (`canonical.rs`, `chunks.rs`) | atrain-core | Pure Rust, no IO. ✅ |
| Catalog/index JSONL parsing | `catalog.rs` | `serde_json` on wasm fine. ✅ |
| Query DB schema + row projection | `query.rs` via rusqlite+bundled | **Decided:** DB itself runs via **wa-sqlite** on the JS side; `atrain-wasm` only produces projected rows (see below). |
| Git operations | `git.rs` | **Excluded.** Web app fetches via GitHub REST API / raw URLs, not git protocol. |
| Filesystem/repo layout | atrain-cli / core IO | Replaced by OPFS-backed JS glue. |

### Decided design: wasm decodes, wa-sqlite owns the DB

(Resolved from the earlier Option A/B sketch — see §10, decision 6.)

`atrain-wasm` exposes "decode shard → stream of projected rows" (sessions,
events, messages, parts, and the `parts_fts` content rows); the TS side
inserts rows into **wa-sqlite**, which is the single SQLite engine for both
projection writes and all UI reads. One engine = no rusqlite-on-wasm build
risk, and persistence stays OPFS-native (§4).

Cost of this choice: the schema DDL and projection SQL exist in two places
(Rust `query.rs` for the CLI, TS for the web app). Mitigation — the schema
stays authoritative in Rust:

- A CI test builds the DB with the CLI (`atrain query rebuild`) and a second
test builds it via the TS projection from the same fixture shards, then
asserts `sqlite_master` schema equality (modulo TS/Rust ordering) and row-for-
row equality of all six tables. Drift fails CI.
- The TS projection module is generated-from/synced-with `query.rs` DDL —
keep a `schema_v*.sql` file checked in next to it, derived mechanically.

The crate does **not** expose UI query functions; reads are plain SQL against
wa-sqlite in TS, mirroring `search.rs`/`query.rs` SQL (including the `parts_fts`
FTS5 table and `snippet()`/`bm25()` search from `search.rs`).

## 4. SQLite-in-wasm on OPFS (item 3 research question)

**Summary of current knowledge (to be confirmed in Spike A/B):**

- OPFS (`navigator.storage.getDirectory()`) is available in all modern
  browsers over HTTPS (secure context) — GitHub Pages qualifies. ✅
- The main wrinkle: OPFS **SyncAccessHandles** require the origin to send
  `COOP: same-origin` + `COEP: require-corp` (and SAB support). **GitHub Pages
  does not let us set response headers.** Sync API + `navigator.storage`
  locking is therefore off the table; we must use **async OPFS handles**
  (`getFileHandle().createSyncAccessHandle` unavailable → use the async
  `FileSystemFileHandle` read/write, or the async variants of
  `createWritable`/`create`), which work everywhere without special headers.
  Multi-tab concurrent access needs a small lock/epoch convention of our own.
- Library options:
  1. **wa-sqlite** — SQLite compiled to wasm with pluggable VFS. Its OPFS VFS
     extension primarily targets the sync-handle path; on GH Pages we use its
     OPFS backend in async mode or a custom VFS over async handles.
     Battle-tested, small. **← Decided (§10, decision 6).**
  2. sql.js (SQLite in-memory + OPFS byte persistence) — kept only as a
     documented escape hatch if wa-sqlite's async OPFS path proves unusable.
  3. Official SQLite wasm build (emscripten OPFS VFS) — requires COOP/COEP →
     **not viable on GitHub Pages**. Ruled out.
- **Requirement on the wa-sqlite build:** it must ship **FTS5** (the CLI's
  search runs on `parts_fts`, an fts5 virtual table — schema v2 in
  `query.rs`). Verify the wa-sqlite prebuild includes FTS5, or build a custom
  amalgamation with `-DSQLITE_ENABLE_FTS5`.

### Spike A (gate for Phase 2) — narrowed after decisions

1. wa-sqlite over async OPFS handles in Chrome + Firefox: create a 50 MB DB
   file, run the real projection inserts (a fixture shard), measure throughput;
   verify persistence across reload; verify behavior with two tabs open
   (validates the lock.json convention).
2. FTS5 check: confirm `CREATE VIRTUAL TABLE ... USING fts5` works in the
   wa-sqlite build; run the CLI's search SQL (`search.rs` snippet/bm25 query)
   against a fixture projection and diff results vs the CLI-built DB.
3. Verdict memo appended to `doc/research-notes.md`.

## 5. GitHub data acquisition & offline-first sync

- **Discovery:** given `owner/repo` (+ optional ref/branch):
  - `GET /repos/{o}/{r}/contents/atrain?ref=...` (or `git/trees?recursive=1`
    filtered to `atrain/`) to enumerate `atrain.toml`, catalogs, shards, media.
  - Respect rate limits: unauthenticated = 60 req/h. Cache every response's
    ETag in OPFS; conditional requests return 304 (rate-limit-free). Optional
    user-supplied PAT (sessionStorage only, never persisted) raises the
    ceiling — stretch goal.
- **LFS resolution:** shards are Git LFS objects; `raw.githubusercontent.com`
  returns pointer files. Resolve pointer → read OID → fetch the blob from
  `https://media.githubusercontent.com/media/{o}/{r}/{ref}/{path}`.
- **CORS — verified empirically 2026-05-18** against
  `liyu1981/atrain@master` (curl header checks; browser confirmation still in
  Spike B but headers are conclusive):
  - `raw.githubusercontent.com` → `access-control-allow-origin: *` ✅
    (pointer file fetched fine: OID `c07a7d17…`, size 3,985,502).
  - `media.githubusercontent.com` → `access-control-allow-origin: *` ✅,
    serves the real 3.9 MB zstd object, and supports `Range` (HTTP 206) ✅ —
    browser `fetch` from the Pages origin will work.
  - `api.github.com` → `access-control-allow-origin: *` ✅ with
    `access-control-expose-headers: ETag, …` ✅ (ETag caching works from JS).
  - `codeload.github.com` (zipball/tarball) → ACAO pinned to
    `render.githubusercontent.com` ❌ — **the zipball fallback is dead**;
    browsers cannot fetch zipballs cross-origin.
- **Consequence:** if the media-URL path ever fails (e.g. repo not on the
  media CDN, ref issues), there is no zipball rescue. Fallback options, in
  order: (a) GitHub LFS batch API (`{repo}.git/info/lfs/objects/batch`) — CORS
  unverified, check in Spike B; (b) surface a clear error and point the user
  at the CLI. Rate-limit mitigation therefore leans harder on ETag/304 caching
  and the optional PAT input.
- **OPFS layout** (per origin, one root `atrain-web/`):

  ```
  atrain-web/
    repos/<repo-slug>@<ref>/
      meta.json            # repo, ref, catalog etags, last sync, archive schema version
      atrain.toml
      catalogs/*.jsonl     # mirrors of atrain/sessions/*.jsonl, atrain.index.jsonl
      shards/<shard_id>/   # raw .zst as downloaded (durable source of truth locally)
      media/<media_id>     # blobs referenced by parts.media_id
      query.db             # projection (disposable; rebuildable from shards)
      lock.json            # tab-liveness epoch for single-writer discipline
  ```

- **Sync flow:** fetch catalogs → diff against `shards` table / local manifest
  → download only missing shards (bounded concurrency, progress via Jotai
  atom) → hash-verify each shard (`file_sha256` from catalog) → project into
  `query.db` → done. A "check for updates" action re-runs catalog fetch and
  increments the projection. Rebuild-from-shards is always available offline.
- **Offline-first semantics:** after first sync, everything (including the UI
  itself, being a static SPA) works with no network; the app detects offline
  state and disables only the GitHub fetch actions.
- **Storage budget:** check `navigator.storage.estimate()`; warn at
  `persist()`-able quota; offer per-repo eviction (delete OPFS dir).

## 6. Frontend (item 4)

- **Stack (decided, §10):** **TanStack Start** — static-export/prerender only
  (GitHub Pages has no server; no SSR at runtime), **Vite 8**,
  **TypeScript 7** (native/Go compiler — Spike D checks toolchain compat:
  wasm-bindgen output types, Vite plugin chain, `@types` resolution),
  **pnpm**, **TanStack Query** for async orchestration (sync progress,
  catalog fetch, retry), **Jotai** for app state (atoms for: current repo,
  sync progress, view state, search query/pagination), **Tailwind CSS v4**,
  and the **Glisse** liquid-glass library (https://glisse.kelvinzhang.ca/)
  for the glass UI surfaces (nav/tab bar, cards, overlays).
  Division of labor: TanStack Query owns *server-ish* async state (GitHub
  fetches, sync jobs); Jotai owns *client* state (UI atoms, selection);
  DB reads are synchronous wa-sqlite calls wrapped in Query functions.
- **Glisse notes:** Spike C — inventory its components (likely glass panels,
  buttons, maybe modals), check bundle size, React version compat, and
  fallback styling when `backdrop-filter` is unsupported (reduced-transparency
  / no-glass theme).
- **Routing (proposed):**

  ```
  /                         → repo picker (recent repos from OPFS + input)
  /r/:owner/:repo           → dashboard (archive overview)
  /r/:owner/:repo/sessions  → session list (filters, pagination)
  /r/:owner/:repo/s/:id     → session timeline (messages/parts/events)
  /r/:owner/:repo/search    → full-text search
  /r/:owner/:repo/stats     → token/cost stats
  ```

- **UI parity map (TUI → web):** Dashboard/Stats → summary cards + small
  charts (keep deps minimal, e.g. hand-rolled SVG or a tiny lib — decide
  later); Sessions list → virtualized table; `show` timeline → message thread
  with collapsible tool-call/reasoning parts; search → result list with
  highlighted snippets. Everything read-only: no seal/stage/doctor actions.
- **Data access:** TanStack Query could be used for async orchestration, but
  per the stack decision **Jotai** owns app state; DB queries are synchronous
  (wasm/sql.js calls), so a thin `queryClient.ts` wrapper + Jotai atoms for
  results/pagination is enough. Keep TanStack Query only if it earns its place
  during sync orchestration.

## 7. Deployment to GitHub Pages (item 5)

- **Location (decided, §10):** a top-level **`web_viewer/`** folder in this
  repo — pnpm workspace root, own `package.json`, own Vite/TanStack Start
  project. Sibling to `crates/` and `website/`, not inside `website/`.
- **Serving:** the app ships as static output under the existing Pages site at
  `/atrain/app/` (Vite/Start `base: '/atrain/app/'`), built from
  `web_viewer/`. Alternative if the subpath fights TanStack Start: a dedicated
  `gh-pages` branch or repo — decide in Phase 6, but `web_viewer/` + Actions
  build is fixed.
- GitHub Actions workflow builds wasm (`wasm-pack`/`wasm-bindgen` +
  `cargo target/wasm32*`), then `pnpm build`, uploads the output to Pages.
  Add to the existing Pages pipeline rather than a new workflow.
- No server, no headers → confirms the header-independent OPFS design in §4.
- Cache/wasm assets: content-hashed filenames; the `.wasm` + `.db`-building
  assets should get long cache headers (Pages default immutable is fine).
- First-load size budget: keep initial JS+gzip under ~300 KB; sqlite wasm
  (~600–700 KB) and shard work lazy-loaded on first repo add.

## 8. Phases & gates

- **Phase 0 — Research spikes (gate for everything else):**
  - A: wa-sqlite over async OPFS handles + FTS5 verification (§4). The
    rusqlite-on-wasm question is closed (not needed under the decided design).
  - B: GitHub fetch path in a real browser: tree API + pointer → media URL
    flow against `liyu1981/atrain` (headers already verified 2026-05-18),
    rate-limit behavior, and LFS batch API CORS as the (only remaining)
    fallback check.
  - C: TanStack Start static export + Vite 8 + Tailwind 4 + Glisse smoke app.
  - D: TypeScript 7 toolchain compat (or pinned fallback to TS 5.x with a
    tracked upgrade note — TS 7 is the Go-native rewrite; if any build tool
    breaks, plan says so explicitly rather than silently downgrading).
  - Outputs: verdicts appended to `doc/research-notes.md`; decisions recorded
    in `doc/decisions.md`.
- **Phase 1 — `atrain-wasm` crate:** decode core (zstd, canonical, catalog)
  exposing projected rows incl. `parts_fts` content; wasm-pack bindings;
  golden-file tests decoding fixture shards from `fixtures/` and comparing
  against the CLI-built `query.db` (schema + rows, per §3).
- **Phase 2 — OPFS + wa-sqlite layer (TS):** storage layout, sync worker,
  hash verify, `query.db` creation/append via wa-sqlite, quota/eviction,
  multi-tab lock.
- **Phase 3 — App shell:** TanStack Start routes, TanStack Query + Jotai
  wiring, Glisse layout, Dashboard + Sessions views against a local fixture
  repo (no GitHub needed).
- **Phase 4 — GitHub integration:** repo input (multi-repo from day one),
  catalog fetch, incremental shard download, LFS resolve, progress UI,
  offline detection.
- **Phase 5 — Session detail, Search, Stats** + polish (a11y, reduced
  motion/transparency, keyboard nav echoing TUI keys 1–4 / j-k).
- **Phase 6 — Pages deploy:** CI workflow, subpath config, size budget check,
  README/docs update; dogfood on a real open repo's archive.

## 9. Risks & mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| wa-sqlite async-OPFS path or prebuild lacks FTS5 | Blocks decided stack | Spike A first; custom amalgamation with `-DSQLITE_ENABLE_FTS5`; sql.js documented as escape hatch |
| GH Pages lacks COOP/COEP → no sync OPFS handles | Perf/concurrency | Design is header-independent from day 1 (async handles only) |
| GitHub API rate limits (60/h unauth) | Sync stalls | ETag/304 caching (ACAO exposes ETag — verified), tree API single call, optional PAT |
| ~~`media.githubusercontent.com` CORS for LFS~~ | — | **Retired:** verified ACAO `*` + Range support on 2026-05-18 (§5) |
| No zipball fallback (codeload CORS locked) | Big-bang failure mode if media path breaks | LFS batch API fallback (Spike B); otherwise clear error + CLI pointer |
| TS 7 (native) ecosystem gaps | Build friction | Spike D; explicit pinned fallback documented in decisions.md |
| Glisse lib maturity/size | UI debt | Spike C; isolate all glass styling behind thin wrappers so it's swappable |
| Big archives exceed memory / quota | Crash or eviction | Per-repo DBs; `storage.estimate()` warnings; per-repo eviction UI; lazy per-shard projection later |
| Schema drift wasm ↔ CLI | Wrong data shown | Golden-file schema+rows test against CLI-built query.db in CI; `schema_version` check in `query_meta` |

## 10. Decisions (resolved 2026-05-18)

All former open questions are settled:

1. **TanStack Start** — static export only for GitHub Pages.
2. **TanStack Query: in** — async orchestration (GitHub fetch, sync jobs);
   Jotai remains the client-state layer (§6).
3. **Location: `web_viewer/`** — top-level folder in this repo, separate pnpm
   project; served under the Pages site (§7).
4. **GitHub CORS: verified** against `liyu1981/atrain` on 2026-05-18 —
   raw/media/api all send `access-control-allow-origin: *`; media supports
   Range/206; **codeload zipball is NOT CORS-open**, so no zipball fallback
   (§5). Remaining browser-level confirmation is Spike B.
5. **Multi-repo in v1** — repo picker + per-repo OPFS dirs from the first
   release; no single-repo MVP.
6. **Search: SQLite FTS5, engine: wa-sqlite** — mirror the CLI exactly:
   `parts_fts` (fts5 virtual table, schema v2 in `query.rs`) and the
   `snippet()`/`bm25()` query shape from `search.rs`. `atrain-wasm` decodes;
   wa-sqlite is the only SQLite engine (§3, §4). rusqlite-on-wasm is out.