# Phase 0 spike — File System Access API (local-folder repo loading)

Companion to [local-repo-plan.md](local-repo-plan.md) phase 0. Harness page:
`web_viewer/scripts/fs-spike.html` (open via any localhost/https static server
in Chromium; run the checks in page order).

Status: **static findings recorded; dynamic checks pending manual run** (no
GUI Chromium in the development environment). Every dynamic item has a design
fallback in the plan, so phases 1–5 are not blocked by the manual run — but
run the harness once on a real machine and fill the results table below.

## Static findings (spec / type surface)

- `window.showDirectoryPicker({ id, mode })` — Chromium-only; requires
  transient user activation; resolves to a `FileSystemDirectoryHandle`; user
  cancel rejects with `DOMException('AbortError')` (silently ignored in the
  plan's flow). `mode: 'read'` is all the viewer needs (L7).
- `FileSystemHandle` surface used by the plan: `kind`, `name`,
  `isSameEntry(other)` (L2 uid reuse / same-name disambiguation),
  `queryPermission()` / `requestPermission({ mode })` → `'granted' |
  'denied' | 'prompt'` (L2 Reconnect card).
- Handles are structured-cloneable → persistable in IndexedDB across browser
  restarts (L2 registry).
- **No absolute path exposure** (privacy): `handle.name` is the leaf name;
  `parent` is `null`/unusable for a directly-picked folder. The harness probes
  `'path' in handle`, `'paths' in handle`, `toJSON()` and the parent chain to
  confirm nothing newer shipped. Consequence (L6): the header copy-location
  button can only copy `folder/<name>` (+ branch) unless a probe comes back
  positive.
- Directory reads: `getDirectoryHandle` / `getFileHandle` / `entries()` async
  iteration; file bytes via `file.arrayBuffer()` or `file.stream()`. The
  viewer's sync already holds whole shard bytes in memory (the GitHub fetch
  path does the same), so a local copy has no new memory profile.
- OPFS writes: `createSyncAccessHandle` (used by the harness) or the existing
  `storage/opfs.ts` helpers; quota via `navigator.storage.estimate()` (L4
  phase 4 warning).

## Manual run — results to record

Run `scripts/fs-spike.html` in Chromium (desktop), pick a repo folder that
contains an `atrain/` archive with shards, then:

| # | Check | Expected | Result |
|---|-------|----------|--------|
| 1 | Pick → `name`/`kind` | leaf name, `directory` | ☐ |
| 2 | `parent` on a directly-picked folder | `null` | ☐ |
| 3 | Path probes (`path`/`paths`/`toJSON`) | all absent → L6 copies name only | ☐ |
| 4 | Save handle → **restart browser** → reload → `queryPermission` | record whether `'granted'` (silent) or `'prompt'` (Reconnect click) | ☐ |
| 5 | `requestPermission` after reload | `'granted'` with one user gesture | ☐ |
| 6 | Read `.git/HEAD` through the stored handle | branch line, proves re-access works | ☐ |
| 7 | Pick same folder again → `isSameEntry` | `true` → uid reuse works | ☐ |
| 8 | Pick a different folder with the same leaf name → `isSameEntry` | `false` → distinct uids | ☐ |
| 9 | Copy a ~64–256 MB shard: read + OPFS write timing | record MB/s; confirms phase-0 perf assumption | ☐ |
| 10 | `navigator.storage.estimate()` | headroom for duplicated shards | ☐ |

Item 4 decides whether the Reconnect card is a no-op fast path (granted) or
always needs one click (prompt); the plan's L2 handles both. Item 9 bounds the
phase-4 quota-warning threshold.