# atrain — execution plan

This document turns `doc/plan.md` into phases and concrete tasks. The architecture and
design decisions remain in `doc/plan.md`; this file is the execution order.

## How to use this plan

- Work phase by phase. A phase starts only after its dependency gate passes.
- Tasks on separate tracks can run at the same time; tasks within a track follow the
  listed dependency.
- A task is done only when it has code, tests, and any user-visible docs. "Works on my
  machine" is not done.
- Keep task IDs stable. Reference them in commit messages and issue trackers.
- Commit policy is in `AGENTS.md`: do not commit unless the user explicitly asks, and
  then make exactly one commit for that request.

## Rough phase map

| Phase | Goal | Depends on | Size | Gate |
|---|---|---|---|---|
| **P0** | Decisions + repository bootstrap | — | S | Decisions recorded; repo builds; CI green |
| **P1** | Archive + query skeleton | P0 | L | Synthetic multi-session shard works end to end |
| **P2** | pi/PiG ingest + first usable archive | P1 | L | Full pi+PiG corpus sealed and queryable; second scan no-op |
| **P3** | opencode + media + oversized payloads | P1, P2 | L | Legacy/v2 reconciled; 79 MB payload and media round-trip |
| **P4** | Query/search/export features | P1 | M | Search, export, stats, tags, diff work from CLI |
| **P5** | TUI | P2, P4 | L | Scan/seal/save/browse from TUI; 10k sessions responsive |
| **P6** | Git automation (single writer) | P2, P3 | M | Cron save/sync/check; recovery merge available |
| **P7** | Hardening + release | P2, P6 | L | Performance targets met; 3-OS CI; release artifact |

Sizes are rough: **S** ≈ 1–2 days, **M** ≈ 3–5 days, **L** ≈ 5–10 days. They are for
ordering, not commitments.

## Suggested first sprint

1. Finish **P0-1 through P0-5** (decisions, workspace, repo hygiene, CI, fixtures).
2. Build **P1-1 through P1-9** (canonical records, staging, seal, shards, catalogs,
   query skeleton, CLI, synthetic end-to-end test).
3. Stop and review the shard format and catalog layout before starting P2.

The first sprint should produce a reproducible synthetic shard and a rebuildable query
DB. That is the checkpoint that de-risks everything after it.

## Critical path and parallel tracks

Critical path:

```
P0 → P1 → P2 → P6 → P7
```

Parallel tracks:

- **Archive track:** P1 archive/shard work → P2 pi/PiG → P3 opencode/media → P6 Git.
- **Query track:** P1 query skeleton → P4 query features → P5 TUI.
- **Quality track:** fixtures and CI from P0, continuously expanded; benchmarks and
  fuzzing in P7.

Integration points:

- P2-7 (first `ls/show/stats`) joins the archive and query tracks.
- P5 starts only after P2 and P4 basics are usable.
- P6 starts after P2/P3 sealing is stable.
- P7 runs continuously from P2 onward; the final phase is release hardening.

---

## Phase 0 — Decisions and bootstrap

**Goal:** remove ambiguity and make the repository buildable before writing real
features.

**Gate:** resolved decisions are recorded, deferred items are listed, the empty workspace
builds, CI is green, and fixtures exist.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P0-1 | Record the resolved decisions from `doc/plan.md` §17 in the manifest defaults and task plan. Defer LFS hosting/quota; fill license/author metadata placeholders. | — | No blocking design TBD remains; deferred items are explicitly listed. |
| P0-2 | Bootstrap the Cargo workspace: `atrain-core`, `atrain-cli`, `atrain-tui`, `rust-toolchain.toml`, fmt/clippy config. | — | `cargo test`, `cargo fmt --check`, `cargo clippy -D warnings` pass on an empty workspace. |
| P0-3 | Repository hygiene: `README.md`, `LICENSE`, `.gitignore` with `/.atrain/` and SQLite transient files, `.gitattributes` for shards/media LFS, `atrain.toml` template. | — | `git check-ignore .atrain/x` succeeds; LFS patterns cover `shards/**/*.jsonl.zst`, `.cbor.zst`, and media packs. |
| P0-4 | CI skeleton: Linux/macOS/Windows matrix, LFS disabled for code builds, fmt/clippy/test. | P0-2 | CI is green on an empty commit. |
| P0-5 | Fixture strategy: anonymized pi and PiG sessions, synthetic opencode DBs (legacy/v2/both), a deterministic oversized-payload generator, a secret-laden fixture. | P0-2 | Fixtures contain no real secrets; the oversized payload is generated at test time so normal CI stays small. |

**Phase 0 exit checklist**

- [x] All §17 decisions are recorded; deferred items are listed.
- [ ] Empty workspace builds on 3 OSes. *(CI matrix covers ubuntu/macos/windows and all gates pass locally, but no git remote exists yet, so GitHub Actions has never run.)*
- [x] `.atrain/` is repo-local and ignored.
- [x] Fixtures cover pi, PiG, opencode, large text, media, and secrets.

---

## Phase 1 — Archive + query skeleton

**Goal:** prove the format and layering with synthetic data before touching real agent
stores. This is the most important phase; a mistake here is expensive to undo.

**Gate:** a synthetic multi-session shard is staged, sealed, cataloged, materialized into
the query DB, and queried through the CLI. The archive contains no SQLite, and no state
is written outside `<repo_root>/.atrain/`.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P1-1 | Canonical record model: versioned `shard_header`, `session`, `session_event`, `message`, `part`, `part_chunk`, `media_ref`, `shard_footer`. | P0-1 | Types serialize/deserialize round-trip; unknown fields are preserved or rejected per spec. |
| P1-2 | Canonical serialization + hashing: JSONL first, deterministic key order/whitespace/numbers, decimal cost, logical and file hashes. | P1-1 | Same input produces the same logical hash across runs; golden hash tests pass. |
| P1-3 | Staging store: per-session fragments, atomic replace, cursor state, repo-root resolution, lock. | P1-2 | Re-scanning a session replaces its fragment atomically; no writes outside `<repo_root>/.atrain/`. |
| P1-4 | Seal policy: accumulate sessions, size and explicit/manual triggers, never split a session, split/retry on hard cap. | P1-3 | Synthetic sessions batch into one shard; boundary and oversized cases behave as specified. |
| P1-5 | Shard writer/reader: zstd stream, header/footer, record counts, zstd frame checksum, logical/file hash, verify. | P1-2 | Shard round-trips; truncated/corrupt shard is rejected with a clear error. |
| P1-6 | Catalog layer: `atrain.index.jsonl`, `atrain.sessions.jsonl`, `media.index.jsonl` append/read, deterministic ordering, merge primitive. | P1-5 | Catalogs are append-only, line-mergeable, and resolve session → shard. |
| P1-7 | Query schema + materializer: SQLite tables, `query_meta`, idempotent shard application, FTS placeholder. | P1-5 | Applying a shard twice is a no-op; query DB can be deleted and rebuilt. |
| P1-8 | CLI skeleton: `init`, `seal`, `status`, `doctor`, `verify`, `query rebuild`, `--json` envelope, exit codes. | P1-3, P1-6, P1-7 | Commands work on synthetic data; `doctor` checks repo-local state and manifest/catalog drift. |
| P1-9 | Synthetic end-to-end test: 3 sessions → staging → seal → index → materialize → `show`/`ls`. | P1-8 | Test proves the full vertical slice, no SQLite archive files, and no `~/.atrain`. |

**Phase 1 exit checklist**

- [x] Synthetic shard is reproducible and verifiable.
- [x] Session boundary rules are enforced.
- [x] Query DB is disposable and rebuildable.
- [x] All local state is under `<repo_root>/.atrain/`.

---

## Phase 2 — pi/PiG ingest + first usable archive

**Goal:** make the tool useful on the largest current sources.

**Gate:** the full pi+PiG corpus scans, stages, seals into shards under the cap, commits
only new data, materializes, and supports `ls`, `show`, and `stats`. A second scan is a
no-op.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P2-1 | Adapter trait, discovery, source config, source kind detection. | P1-5 | Adapter can enumerate sessions without parsing bodies. |
| P2-2 | pi/PiG JSONL parser: session header, events, message roles, parts, tool calls/results, usage/cost, timestamps, project from cwd. | P2-1 | Every observed pi event/part type maps correctly; unknown types become `session_event`. |
| P2-3 | Incremental cursors: size/mtime/inode/prefix hash, partial final line, rewrite/truncate detection. | P2-2 | Append-only scans read only new lines; rewrite triggers a full session reparse. |
| P2-4 | Staging integration: per-session fragment write/replace, session hash, idempotent re-scan. | P2-2, P1-3 | Re-scanning unchanged sessions writes nothing; changed sessions replace only their fragment. |
| P2-5 | Seal/save integration + LFS preflight: accumulation, size/hash verify, commit only sealed shards. | P2-4, P1-4, P1-6 | Full pi+PiG corpus produces shards under the cap; no-op save produces zero LFS objects. |
| P2-6 | Basic redaction before publish: provider keys, tokens, auth headers, env-style secrets, allowlisted source fields. | P2-2 | Secret fixture never appears in staging, shards, query DB, FTS, or logs. |
| P2-7 | Materialize + `ls`, `show`, `stats` for pi/PiG. | P2-4, P1-7 | CLI can list, inspect, and summarize real sessions; direct shard `show` fallback works. |
| P2-8 | Full-corpus run + golden/idempotency/incremental tests. | P2-5, P2-6, P2-7 | Full corpus run is repeatable; second scan is a no-op; re-materialization is identical. |

**Phase 2 exit checklist**

- [x] Full pi+PiG corpus is sealed into shards, none over the hard cap.
- [x] Many sessions batch into one shard; no per-session sharding.
- [x] Second scan and second materialization are no-ops.
- [x] No secrets from the fixture reach any output.

---

## Phase 3 — opencode + media + oversized payloads

**Goal:** ingest the second source family and handle the data shapes that break naive
parsers.

**Gate:** legacy/v2 opencode rows reconcile, the 79 MB payload round-trips, media packs
verify, and credential tables are never read.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P3-1 | opencode schema detection: legacy `session/message/part` and `session_v2/session_message/session_part`. | P2-1 | Adapter detects table families and reports schema version. |
| P3-2 | Consistent snapshot: busy timeout, backup API or copy of `opencode.db` + WAL/SHM. | P3-1 | Locked/live DB is read correctly without writing to opencode's DB. |
| P3-3 | Map opencode rows to canonical records; reconcile legacy/v2 by session/message ID; derive tool calls. | P3-1, P1-1 | Both families materialize once; no duplicate messages; tool call IDs preserved. |
| P3-4 | `part_chunk` splitting/reassembly for oversized text/JSON. | P1-1, P3-3 | 79 MB payload round-trips exactly; record memory stays bounded. |
| P3-5 | Media pack writer/reader/index: blob hash, pack offsets, dedup, `store_images=separate` or `none`. | P1-5 | Images round-trip; duplicate blobs store once; missing/corrupt pack is reported. |
| P3-6 | Redaction audit for opencode tool output and metadata. | P3-3 | Credential/account tables are never read; secret fixture stays clean. |
| P3-7 | Tests: legacy-only, v2-only, both, locked/WAL, huge payload, media. | P3-2–P3-5 | Synthetic fixtures pass; real opencode DB scans without lock errors. |

**Phase 3 exit checklist**

- [x] Legacy and v2 tables reconcile to one canonical session/message set.
- [x] 79 MB payload and media packs round-trip.
- [x] No credential/account/auth tables are touched.
- [x] Shards stay under the hard cap.

---

## Phase 4 — Query, search, and export features

**Goal:** make the archive useful for investigation, independent of source work.

**Gate:** `search`, `stats`, `export`, `tag`, `annotate`, and `diff` work from the CLI;
the query DB can be rebuilt from shards with identical results.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P4-1 | FTS5 schema, incremental build, rebuild, query API. | P1-7 | Search finds messages/parts/tool names; rebuild matches incremental results. |
| P4-2 | Filters/sorting/pagination: source, project, model, date range, tag, session state. | P4-1 | `ls` and `search` compose filters without loading everything into memory. |
| P4-3 | Stats rollups: sessions/messages/tokens/cost/tool usage by day/source/project/model; archive/LFS size report. | P4-1 | `stats --json` is stable and matches raw archive counts. |
| P4-4 | Export: `md`, `json`, `jsonl`, `--canonical`; single session and filtered sets. | P4-2 | Canonical export re-imports to identical logical records. |
| P4-5 | Tags/annotations: append to `annotations.jsonl`, materialize into query DB, list/filter. | P4-2 | Tag/annotate survives query rebuild; no shard rewrite. |
| P4-6 | Session diff: turn/tool structure comparison. | P4-2 | Two sessions produce a readable structured diff. |
| P4-7 | Query tests + performance: 10k sessions, 10M FTS rows, rebuild. | P4-1–P4-6 | Targets in plan §13 are met on the fixture corpus. |

**Phase 4 exit checklist**

- [ ] Search/export/stats/tags/diff work from CLI.
- [ ] Query rebuild is deterministic.
- [ ] Large-archive queries stay within targets.

---

## Phase 5 — TUI

**Goal:** a human-friendly browser and scan/seal/save control surface on top of the core.

**Gate:** a user can scan, seal, save, browse, search, and inspect sessions from the TUI;
the 10k-session list stays responsive; the TUI never auto-pushes.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P5-1 | App shell: event loop, theme, keymap, help overlay, `--print-keys`, `NO_COLOR`. | P2-7, P4-2 | TUI starts on 80x24 and exits cleanly. |
| P5-2 | Dashboard/status: archive/staging/query sizes, counts, seal trigger, source health, errors. | P5-1 | Status matches `atrain status --json`. |
| P5-3 | Sessions list: filters, fuzzy search, sorting, pagination. | P5-1, P4-2 | 10k sessions render/filter within target. |
| P5-4 | Session detail: virtualized timeline, collapsible parts, canonical inspector. | P5-3 | Large sessions open without loading all rows. |
| P5-5 | Search view: FTS query, snippets, jump to message. | P5-1, P4-1 | Search results navigate to the correct detail row. |
| P5-6 | Scan/Seal/Save view: source choice, progress, cancel, staged/sealed bytes, explicit save. | P5-1, P2-5 | No auto-push; cancellation leaves staging consistent. |
| P5-7 | Stats/archive budget view: rollups, compression ratio, projected LFS growth. | P5-1, P4-3 | Numbers match CLI JSON output. |
| P5-8 | Maintenance/doctor view: verify, query rebuild, cache prune, media/LFS state. | P5-1, P1-8 | Operations require confirmation and report results. |
| P5-9 | Snapshot/keybinding tests. | P5-2–P5-8 | `TestBackend` snapshots cover every view; all keys documented. |

**Phase 5 exit checklist**

- [ ] Browse/search/inspect work without a terminal glitch at 80x24.
- [ ] Scan/Seal/Save show exact byte counts and never push automatically.
- [ ] UI reads only the query layer; archive writes go through the core service.

---

## Phase 6 — Git automation (single writer)

**Goal:** make the archive safe to operate from cron for a single writer.

**Gate:** `git save`/`git sync`/`git check` work end to end, LFS/size preflight is
enforced, and a catalog merge is available as a recovery tool.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P6-1 | `git save`, `commit`, `sync`, `check` orchestration with locks and clear no-op behavior. | P2-5, P3-5 | Cron scan→seal→commit→push works; no-op produces no commit. |
| P6-2 | Size/hash/image preflight: reject over-cap objects, verify LFS tracking, reject SQLite/temp files. | P6-1 | Simulated oversized shard is refused before staging. |
| P6-3 | Catalog merge recovery: dedupe shard and session lines, deterministic sort. | P1-6 | Two conflicting catalogs can be repaired deterministically. |
| P6-4 | Duplicate-session recovery policy: same session in two shards, newest/most-complete wins, conflicts reported. | P6-3 | Materializer reports, not silently drops, duplicates. |
| P6-5 | CI/cron example and docs: LFS checkout, save/sync workflow, failure modes; decide LFS hosting/quota before publishing. | P6-1 | A documented workflow runs in a test repo/CI simulation; hosting choice is recorded. |
| P6-6 | Optional hooks: pre-commit size/state checks, pre-push unsealed-data warning. | P6-1 | Hook install/uninstall is idempotent. |
| P6-7 | Git tests: simulated LFS, catalog recovery merge, duplicate sessions, rollback on preflight failure. | P6-1–P6-4 | Tests pass without network access. |

**Phase 6 exit checklist**

- [ ] Cron workflow is documented and tested for one writer.
- [ ] Recovery merge handles conflicting catalogs and duplicate sessions.
- [ ] Size preflight refuses dangerous objects before commit.
- [ ] LFS hosting/quota choice is recorded before publishing.

---

## Phase 7 — Hardening and release

**Goal:** make the tool trustworthy, fast, documented, and installable.

**Gate:** performance targets are met, corruption recovery is tested, docs are complete,
and a release artifact builds on three OSes.

| ID | Task | Depends | Done when |
|---|---|---|---|
| P7-1 | Benchmarks + performance pass: parse, canonicalize, compress, seal, materialize, FTS. | P2, P4, P5 | Targets in plan §13 met or documented deviations. |
| P7-2 | Fuzz/property tests: JSONL/CBOR parser, canonical serializer, ID derivation. | P1-2, P1-5 | No crashes/panics on malformed input; findings fixed. |
| P7-3 | Corruption/recovery: truncated shard, bad footer, missing media pack, corrupt query DB, repair commands. | P1-5, P3-5, P4-7 | Each failure has a clear error and a tested recovery path. |
| P7-4 | Compression tuning: CBOR evaluation, dictionary training/versioning, cold level-19 repack, size budget. | P1-5, P2-8 | Archive stays within budget; codec choice documented. |
| P7-5 | Cross-platform packaging and release: cargo build/install, versioning, checksums. | P0-4, P7-1 | Release artifact builds on Linux/macOS/Windows. |
| P7-6 | Documentation: README, CLI reference, archive format spec, recovery/runbook, privacy notes. | P2–P6 | A new user can install, scan, seal, save, browse, and recover from docs. |
| P7-7 | Release candidate validation: full corpus, fresh clone, rebuild, search, merge, LFS round-trip. | P7-1–P7-6 | End-to-end acceptance run passes; known limitations documented. |

**Phase 7 exit checklist**

- [ ] Performance and size budgets met.
- [ ] Corruption/recovery paths tested.
- [ ] 3-OS CI and release artifact.
- [ ] Docs cover install, daily use, Git/LFS, and recovery.

---

## Later / explicitly out of scope for v1

- `claude-code`, `codex`, and other adapters.
- Global content-addressed chunk store and cross-shard dedup.
- Semantic/vector search or embeddings.
- Web UI or sync server.
- Automatic shard repacking as a background behavior.
- Multi-machine concurrent writers. V1 is single-writer; catalog merge is a recovery
  tool only.
- LFS hosting/quota choice is deferred to Phase 6, before publishing.

These can be added behind the existing record, adapter, and query interfaces without
changing the v1 archive format.
