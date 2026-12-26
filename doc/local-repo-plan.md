# Load a local git repo in the web viewer — plan

Status: **planned**. No code yet; this document is the design. Open
questions resolved 2026-12-26 (see § Open questions → resolved).

## Problem / goal

The viewer only loads archives from a git forge over the network
(`hosts/github.ts` → raw/media.githubusercontent.com). Users who keep an
atrain archive in a repo **on their own disk** have to push it somewhere to
browse it. Goal: a home-page control that asks the browser for a local
folder via the **File System Access API** (`showDirectoryPicker`), then runs
the same pipeline the GitHub flow uses — with "downloading" replaced by
"copying" from the folder into OPFS. Everything stays on the machine: no
network, no writes back to the folder.

Two follow-on requirements:

1. **Remember the folder** — once picked, the handle is persisted so later
   visits reopen the archive without re-picking (permission re-check aside).
2. **Header location action** — the forge repo header link
   (`https://<host>/<owner>/<repo>`, `r.tsx`) becomes, for local repos, a
   "copy folder location" button with a toast confirmation.

## Current architecture (the seams we reuse)

- `hosts/types.ts` — `RepoRef { host, owner, repo, ref }` + `HostAdapter`
  (parseSegments / resolveSha / rawUrl / mediaUrl); registry in `hosts/index.ts`
  with `parseRepoInput` and `canonicalRepoParam` (`repo=<host>/<owner>/<repo>`).
- `hosts/github.ts` — forge fetches **and** the forge-agnostic helpers
  (`fetchCatalogs`, `fetchLfsOrRawFile`, `parseJsonl`, `parseLfsPointer`,
  `dedupeShardIndex`, `normalizeSessionCatalogEntry`, `MEDIA_INDEX_PATH`).
- `sync/sync.ts` — `syncRepo`: phase cards (catalog → shards → project →
  save), bounded download pool with docker-style rows, sha256 verification,
  OPFS writes, projection through `atrain-wasm` into wa-sqlite, query.db
  persistence; `openLocalArchive` for the offline path; `runPool`,
  `projectShardInto`, `ingestMediaIndex` are the reusable internals.
- `storage/repoStore.ts` — per-repo OPFS layout `repos/<slug>/…`,
  `repoSlug = host__owner__repo@ref`, `RepoStore.list()` (cached cards),
  `withRepoLock` (Web Locks, single writer across tabs).
- `app/archive.ts` — `ActiveArchive`, `openLocal`, `runSync`, `archiveKey`,
  `evictRepo`.
- UI — home page (`routes/index.tsx`): input + Load, cached-repo cards with
  Update/Evict; `routes/r.tsx`: deep-link handling, cached lookup by
  host/owner/repo/ref, header card with the forge link + source line.

Key insight: the only truly forge-specific steps are **resolving a ref to a
sha** and **fetching bytes by URL**. Everything downstream (hash-verify →
OPFS → project → query.db → views) is source-agnostic.

## Design

### L1 — Identity: a synthetic `RepoRef` for local folders

A local folder has no owner/repo/sha. Synthesize one:

- `host: 'folder'` (new known host token; never resolves over network).
- `owner: <folder name>` — display only (`handle.name`).
- `repo: <uid>` — a short random id (e.g. 8 hex chars) minted on first pick;
  this is the real identity, so two folders named `atrain` don't collide.
- `ref: 'HEAD'` — constant; the working tree is the source of truth. No git
  object parsing, no history, no sha. If `.git/HEAD` exists, its branch name
  is recorded in `meta.source` for display only (`folder/<name>@main`).

Canonical URL param: `repo=folder/<uid>` (special-cased in
`parseRepoInput`/`canonicalRepoParam`; the two- and three-segment forge rules
are untouched). `owner` rides along in cache meta for display.

`folder` refs are **not shareable**: a `folder/…` deep link on another
machine resolves to a "folder not on this device" state (L5), never an error
page.

### L2 — Remembering the folder: handle registry in IndexedDB

New `storage/handleStore.ts`:

- On first pick: store `{ uid, name, handle }` in an IndexedDB object store
  (`FileSystemDirectoryHandle` is structured-cloneable).
- On later visits: `RepoStore.list()` already enumerates OPFS caches; for
  `host === 'folder'` entries, look up the handle by uid and
  `handle.queryPermission()`:
  - `'granted'` → open silently (offline path, `openLocalArchive`).
  - `'prompt'` → cached card shows a **Reconnect** state; one click
    (user gesture) calls `handle.requestPermission()` and resumes.
  - `'denied'` → card shows a broken badge; re-pick replaces the entry.
- Re-picking the *same* folder (fresh `showDirectoryPicker` result) is
  matched against stored handles with `handle.isSameEntry(other)` to reuse
  the uid instead of minting a new one (keeps the cache valid). Two
  same-named folders therefore get distinct uids and distinct caches.
- Permissions are requested with `{ mode: 'read' }` — the viewer never asks
  for write, and never writes into the user's folder.

### L3 — Local source adapter (`hosts/local.ts`)

Not a `HostAdapter` (no URLs); a small module mirroring what `syncRepo`
needs from `hosts/github.ts`:

- `readArchiveText(ref, relPath)` — read `atrain/atrain.toml`,
  `atrain.index.jsonl`, `atrain.sessions.jsonl`, `annotations.jsonl`,
  `media.index.jsonl` through the handle; missing file → `null` (same
  contract as the fetch layer's 404 handling).
- `readArchiveBytes(ref, relPath)` — shard/pack bytes.
- **LFS guard**: shard files in a real checkout can still be LFS *pointers*
  (if the user never ran `git lfs pull`). Detect the
  `version https://git-lfs.github.com/spec/v1` header and fail with a clear
  "run `git lfs pull` in the repo" error instead of a hash mismatch.
- Reuse the existing forge-agnostic helpers (`parseJsonl`,
  `dedupeShardIndex`, `normalizeSessionCatalogEntry`); if they stay buried in
  `github.ts`, move them to a shared `hosts/common.ts` in this phase
  (mechanical).

Validation on pick: the folder must contain `atrain/atrain.toml` **and**
`atrain/atrain.index.jsonl`, else "not an atrain archive" with a pointer to
`atrain init`. A missing `.git` is fine (plain archive folder); a `.git`
without `atrain/` gets the same error.

### L4 — Sync: copying instead of downloading

`syncLocalRepo(ref, opts)` in `sync.ts`, sharing the phase machinery:

1. **catalog** — read the five archive files via L3 (no network); parse with
   the shared helpers. Phase card: "Reading archive catalogs".
2. **shards** — for each index entry: skip already-applied-and-matching
   (same as today); otherwise **copy** bytes from the handle into the same
   OPFS `RepoStore`, sha256-verify exactly like a download, emit the same
   docker-style progress rows ("Copying shards"). Keep `runPool` (concurrency
   4 is plenty — this is local IO). A cached OPFS shard that still hashes
   correctly needs no copy at all (same short-circuit as today).
3. **project / save** — unchanged: `projectShardInto`, `ingestMediaIndex`,
   `saveQueryDb`, catalog writes, `store.meta`.

Implementation choice: extract the phase-emitter + pool + passes 2–3 into a
small `SyncPipeline` that takes a `Source` interface
(`readCatalogs()` / `readShardBytes(path, onBytes)`), with `syncRepo` and
`syncLocalRepo` as thin wrappers — or, if that refactor balloons, keep
`syncLocalRepo` as a sibling function calling the same helpers. Decide in
phase 2; the sibling-function route is the safe default.

**Working-tree semantics**: files are read as they are on disk, uncommitted
changes included — that is "the current state of my repo". A shard whose
on-disk hash differs from an applied one means a re-seal happened: local
sync re-copies and re-projects it (drop the old projection rows first)
instead of throwing "shard changed; rebuild required" the way the immutable
forge flow does.

**Update/Resync**: the card/header action re-reads catalogs from the folder
and runs the incremental sync (new shards land, changed shards re-project).
There is no "latest commit" concept — the folder is always current.

### L5 — UI

Home page (`routes/index.tsx`):

- New **"Open local folder…"** button next to Load. Feature-detect
  `window.showDirectoryPicker`; on browsers without it (Firefox/Safari) the
  button shows an error telling the user to switch to a Chromium-based
  browser — no `webkitdirectory` fallback (resolved, Q1). The forge input
  flow is untouched and keeps working everywhere.
- Pick → validate (L3) → mint/reuse uid (L2) → persist handle → `runSync`
  with the local pipeline → navigate to `/r?repo=folder/<uid>`.
- Abort at the picker → no state change.

Cached cards (`RepoStore.list()` entries with `host: 'folder'`):

- Folder icon + `<folder name>` + the `folder/<name>@<branch>` source line;
  size/evict behave as today (evict deletes only the OPFS cache).
- **Reconnect** state when permission is `'prompt'` (L2).

`routes/r.tsx`:

- Header title for folder refs: `<folder name>` (no anchor), sub-line
  "local folder · last sync …" instead of "synced from GitHub".
- **The forge link becomes a copy-location button** (per requirement 2):
  same slot and size as the `https://<host>/<owner>/<repo>` link, but a
  button that copies the folder location to the clipboard and shows a toast
  "Folder location copied". See L6 for what "location" can contain.
- Deep link to `folder/<uid>` with no handle/permission: friendly state —
  "This archive lives in a local folder on another machine" + (same device,
  permission prompt) a Reconnect button.
- "synced from GitHub" copy branches on `host === 'folder'`.

### L6 — "Copy folder location": what we can actually copy

The File System Access API deliberately does **not** expose the absolute
path of a picked folder (privacy). What is available:

- `handle.name` — the folder's leaf name (always).
- Optionally, a parent chain via `handle.parent` — usually `null`/unusable
  for a directly-picked folder.
- Phase 0 spikes the current Chromium surface for any path exposure
  (e.g. `parent` traversal, newer permission-gated APIs). Whatever exists at
  implementation time is the spec's upper bound.

Spec (honest-best-effort):

- Copy string = the best location string available: full path if the browser
  exposes one (future-proof), else `folder/<folder name>` + the branch from
  `.git/HEAD` when known, e.g. `~/… unknown — folder "atrain" @ main`.
  Concretely: copy the folder name and show the toast; if a path-like string
  was ever obtained (spike), prefer it.
- Toast: wire the kit's `GlassToaster` (`components/liquid-glass/glass-toast.tsx`,
  already vendored and bundled) as a global provider in `__root.tsx` — one
  small phase item, reusable for future confirmations (evict, resync).
  Fallback if wiring drags: the SessionViewer-style inline "Copied" micro-
  feedback pattern already in the codebase.

### L7 — Privacy & security notes

- Read-only handle mode; nothing is written to the user's folder; the app
  remains a static Pages site with zero network calls for local repos.
- Copies live in OPFS under the viewer's origin (browser-profile storage,
  not encrypted at rest beyond that) — same exposure as the GitHub cache.
- The handle is stored per-origin in IndexedDB; revoking site data removes
  it (re-pick required). Evict deletes the OPFS cache but **keeps the
  registry entry** (resolved, Q3): the card then offers "Re-open", which
  re-picks via the `isSameEntry` match (L2) instead of re-minting a uid.

## Phases

- **Phase 0 — spike (half day, Chromium).** Confirm empirically: handle
  persistence in IndexedDB across browser restarts; `requestPermission`
  behaviour for persisted read handles (prompt vs silent); `isSameEntry`
  reliability; copying a 64–256 MB shard from handle → OPFS (time + memory);
  probe any path-exposure surface for L6.
- **Phase 1 — storage seams.** `handleStore.ts` (IndexedDB registry, uid
  mint/reuse), `hosts/common.ts` extraction, `RepoMeta` gains
  `localName`/`localBranch` display fields; unit tests for the registry with
  fake handles.
- **Phase 2 — local source + sync.** `hosts/local.ts` (reads + LFS guard +
  archive validation), `syncLocalRepo` reusing the phase machinery, changed-
  shard re-projection; unit tests (pointer guard, validation, catalog parse).
- **Phase 3 — UI.** Home button + picker flow, cached-card local variant +
  Reconnect, `r.tsx` header (title, sub-line, copy-location button),
  GlassToaster wiring, `parseRepoInput`/`canonicalRepoParam` local branch.
- **Phase 4 — edges.** Permission denied mid-sync, OPFS quota errors
  (`navigator.storage.estimate` warning near the limit), aborts, multi-tab
  (already covered by `withRepoLock`), same-name folders, the unsupported-
  browser error (Q1).
- **Phase 5 — docs + verification.** README section; manual matrix
  (Chromium light/dark, offline reload, folder moved/renamed on disk →
  reconnect flow, uncommitted-change resync); bundle delta check (expect ~0 —
  no new dependencies).

## Risks

- **Storage duplication**: local shards are copied into OPFS on top of the
  on-disk originals (same as any forge cache). Mitigation: existing evict UI
  + a quota warning; a future "read-through" mode (query from the handle
  directly) is deliberately out — copying keeps one code path and works when
  the folder is unmounted.
- **Path copy under-delivers** (L6): the button may only be able to copy the
  folder name. The toast wording must not promise a full path it doesn't
  have; spike output decides the final string.
- **Non-Chromium browsers**: the feature is Chromium-only in v1 with no
  fallback — the button's error must clearly say to switch browsers, and the
  forge flow stays the universal path.
- **`isSameEntry`/handle quirks across versions**: fallback is a fresh uid +
  fresh cache (worst case: a duplicate cache the user can evict).
- **Windows file locks / OneDrive-synced folders**: reads are fine; a folder
  being moved mid-session surfaces as a read error → the Reconnect/re-pick
  state.

## Open questions — resolved (2026-12-26)

1. **Non-Chromium fallback:** none. Browsers without the File System Access
   API get an error telling the user to switch to a Chromium-based browser;
   no `webkitdirectory` path.
2. **Resync:** manual (the Update/Resync button), consistent with the forge
   flow. No auto-resync on focus.
3. **Evict:** drops the OPFS cache, keeps the registry entry; the card offers
   "Re-open" (re-pick matched by `isSameEntry`, uid preserved).
4. **Host token:** `folder` (chosen over `localhost`, which would imply a
   network endpoint): `repo=folder/<uid>`.