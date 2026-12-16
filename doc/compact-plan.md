# Plan: `atrain compact` — shard consolidation

Status: **implemented** (phases D1–D3). Problem statement, design, and phasing
for merging many small shards into one big shard, with the investigation and
Git LFS handling the user asked for. No code yet.

## 1. Problem

- Along with many commits, `atrain seal` keeps appending small shards under
  `atrain/shards/`. Each shard is an independent zstd stream (no dictionary
  reuse) plus per-file overhead (LFS pointer, catalog lines, one HTTP request
  in the viewer), so the effective compression ratio and the viewer download
  both degrade as shard count grows.
- Compaction rewrites archive history, so it must not run automatically or
  too often. The user decides, informed by a local investigation reported
  through `atrain doctor`.

## 2. Current lifecycle (baseline)

- `seal` writes `atrain/shards/YYYY/MM/<shard-id>.jsonl.zst` and appends one
  line per shard to `atrain/atrain.index.jsonl` (file_sha256, logical_sha256,
  counts) and one line per session to `atrain/atrain.sessions.jsonl`.
- `commit` stages the shard-dir pathspec (`git add -- atrain/shards`), which
  also stages **deletions** of removed shard files; LFS tracks
  `atrain/shards/**/*.jsonl.zst`.
- `archive verify` re-hashes indexed shards; `cache rebuild` projects shards
  into the disposable query DB; `archive repair` drops corrupt shards and
  rebuilds.
- The viewer downloads every indexed shard for a pinned ref into OPFS and
  projects it; N shards = N downloads per ref.

## 3. Investigation: doctor shard report (phase D1)

Add a doctor check named `shards` (human + JSON, part of `doctor::run`):

- `shard_count`, total compressed / uncompressed bytes, overall ratio.
- median / min / max compressed shard size.
- `small_shards`: count below a threshold (default 1 MiB compressed).
- `orphans`: shard files on disk that no catalog line references.
- A recommendation line, e.g. *"consider `atrain compact`: 84 shards, median
  0.4 MiB, 31 below 1 MiB"* when `shard_count > 32` and median below the
  small-shard threshold; otherwise "shard layout healthy".
- `doctor --fix` must **not** auto-compact (rewriting history is a user
  decision); it may only GC orphans if we choose, otherwise orphans are
  removed by `compact` itself.

This gives the user exactly the data needed to decide whether compacting is
worth it, without a separate investigation tool.

## 4. Compact command (phase D2)

`atrain compact [--dry-run] [--json] [--repo PATH]`

Semantics (single-writer, under the same repo lock as seal/commit):

1. Read catalogs; candidate set = indexed shards that exist on disk. If
   `≤ 1` candidate: no-op report ("nothing to compact").
2. Build the merged shard:
   - new id via `ids::shard_id(author_hash, sessions)` (deterministic like
     seal's);
   - new `shard_header` (record_codec/compression/tool_version/source_kinds)
     and `shard_footer` (new record/session counts + logical_sha256);
   - body = every session's record run **copied verbatim**, ordered by
     `(started_at, id)` like seal. Session logical content stays byte-identical,
     so session hashes are unchanged.
   - streaming: decompress each old shard and feed the new zstd encoder in a
     stream (bounded RAM even for GB-scale merges); temp file + rename into
     `atrain/shards/` (any depth matches the LFS pattern).
3. Rewrite catalogs atomically (temp + rename): `index` = the single new
   entry; `sessions` remapped to the new shard id.
4. Delete the old shard files from the working tree. They become deletions
   for the next `atrain commit` (the shard-dir pathspec stages them).
5. Rebuild the query DB from the new shard (same path as `repair`/`cache
   rebuild`) so `status`/`ls` stay consistent; report it.
6. Envelope (`--json`): `shards_before/after`, bytes and ratio before/after,
   `new_shard_id`, `sessions_preserved`, `orphans_removed`, `dry_run`.

Atomicity / interruption: write the new shard first, then catalogs, then
delete old files. An abort between steps leaves orphan shard files — harmless
(`verify` only checks indexed shards; doctor counts them) and cleaned by the
next `compact`. `--dry-run` prints the plan (ids, counts, bytes) without
writing anything.

Untouched by design: media packs, annotations, stage cursors, `.atrain/`
locks/logs, and any ref other than the working tree.

## 5. Git & LFS handling (phase D3)

- **Working tree + index**: old shard files are deleted; `atrain commit`'s
  `git add -- atrain/shards` records the deletions together with the new
  shard. Verify with a test (seal ×3 → compact → commit → `git show --stat`
  shows N-1 deletions + 1 addition). If any git version misbehaves, fall back
  to an explicit `git rm` list — but the pathspec should suffice.
- **Pre-commit hook**: deletions don't violate the "untracked zst must be
  LFS-tracked" rule; no hook change expected (test it).
- **Local LFS store**: after commit+push, `git lfs prune` reclaims local
  objects that old commits no longer need. Document it; do not run it
  automatically.
- **Remote storage**: GitHub keeps old shard objects in history; only a
  history rewrite (`git filter-repo`/BFG over the old shard paths) shrinks
  the repo, which rewrites history and breaks pinned refs. Out of scope for
  automation — documented as an optional manual recipe with warnings.
- **Viewer**: pinned refs are immutable, so old refs keep their many-shard
  layout and still open; a new ref (post-compact) is a single-shard download.
  No viewer code change.

## 6. CLI / docs surface

- `cli-reference.html`: `compact` entry + envelope fields.
- `git-automation.html`: LFS cleanup guidance (prune, optional filter-repo).
- `recovery-and-troubleshooting` / runbook: orphan-shard row.
- `llms.txt`, `skills/atrain/SKILL.md` (and the installed pig skill): mention
  `atrain compact` and the doctor shard report.
- README CLI block: one line.
- Rebuild the search index after doc edits.

## 7. Tests & validation

- Unit: seal N synthetic shards → compact → single shard; catalogs rewritten;
  session hashes unchanged; `verify` passes; `cache rebuild` yields identical
  session/message counts; `--dry-run` writes nothing; ≤1-shard no-op; orphan
  GC counted.
- E2E in a scratch git repo: seal ×3 → compact → commit → re-open → ls/show/
  export identical to pre-compact output.
- Doctor: recommendation appears under the thresholds; JSON fields stable.
- LFS: pre-commit hook still passes after compact (deletions only).

## 8. Phases

1. **D1** — doctor `shards` investigation report (+ tests).
2. **D2** — compact core: merge, catalog rewrite, orphan GC, query rebuild,
   `--dry-run` (+ tests).
3. **D3** — git/LFS integration checks, docs, skill sync, search index.

## 9. Risks / open questions

- **Memory**: merged shard can be large; streaming zstd in/out is mandatory.
  **Verified 2026-12-16**: `zstd` 0.13.6 `zstd::Encoder` (the same API
  `archive.rs` uses) accepts incremental `write_all`/`flush` calls with
  `ChecksumFlag(true)` + `EnableLongDistanceMatching(true)` and `finish()`
  closes one valid frame; 1.9 MB written in 2000 chunks round-trips exactly.
  No custom streaming writer needed.
- **Cost**: compact is a full read+decompress+compress of the archive under
  the repo lock; document expected duration and run it off-peak.
- **Expectations**: compact reduces future download size and ratio going
  forward; it does not shrink existing remote history (see §5).
- **repair interaction**: compact only merges indexed + existing shards;
  shards dropped by `repair` are orphans the next compact/doctor cleans.
- **Thresholds**: the doctor recommendation thresholds (shard count, small
  size) are defaults to tune after real use; keep them constants in one place.