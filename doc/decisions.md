# atrain — v1 decision register

Status: recorded (P0-1). This is the authoritative checklist for `doc/plan.md` §17.
The design rationale lives in `doc/plan.md`; the task ordering lives in
`doc/execution-plan.md`. This file only tracks decision state so nothing blocking
remains ambiguous.

## Recorded decisions (locked for v1)

| # | Decision | Where recorded |
|---|---|---|
| 1 | Single repository: tool source + archive data in one repo; no split data repo. | plan §9, §17 |
| 2 | JSONL is the default record codec; CBOR is optional future work. | plan §8.3, §9 `[archive].record_codec` |
| 3 | Thresholds: 256 MiB uncompressed accumulation, 64 MiB compressed soft target, 256 MiB hard cap, 512 MiB absolute refusal. | plan §8.6, §9 `[seal]` defaults |
| 4 | Seal policy is size-only; `atrain seal` / `atrain save --seal` for small archives; no age trigger. | plan §8.6, §9 `[seal].seal_policy = "size"` |
| 5 | Media: separate binary media packs, never inline/base64. | plan §8.8, §9 `[media].store_images = "separate"` |
| 6 | Compression: zstd level 9 + 64 KiB dictionary at seal; level-19 cold repack optional. | plan §8.7, §9 `[archive]` |
| 7 | Large payloads: `max_record_bytes = 8 MiB`, `part_chunk_bytes = 4 MiB`. | plan §8.8, §9 `[seal]` |
| 8 | Media pack format: length-prefixed blob pack + `media.index.jsonl`. | plan §8.8 |
| 9 | Query DB auto-materializes on first browse/query if missing or stale. | plan §8.10, §9 `[query]` |
| 10 | Keep `atrain.sessions.jsonl` for fast `ls`/`show` without the query DB. | plan §8.10 |
| 11 | v1 sources: pi, pi-in-go/PiG, opencode only. | plan §7, §9 `[sources]` |
| 12 | Redaction on by default; home paths preserved unless configured otherwise. | plan §12, §9 `[privacy]` |
| 13 | Git sync: single writer; catalog merge is a recovery tool only. | plan §8.11 |
| 14 | Shard organization with committer separation: top-level committer hash directory preserves content-determined shard IDs and query-layer invariants. | plan §8 (shard layout) + doc/shard-reorg-plan.md (migration plan) |
| 15 | Shard reorg analysis recorded as ADR; committer‑namespace directory added atop content-determined shard IDs. | doc/decisions.md (this file) |

## Explicitly deferred (not v1 blocking)

| Item | Deferred to | Note |
|---|---|---|
| LFS hosting / quota choice | P6-5 (decided) | Git LFS in the same GitHub repo (single repository, decision #1). Free tier: 1 GB storage + 1 GB bandwidth/month; paid packs $5 per 50 GB. Revisit if the archive approaches ~10 GB or the bandwidth limit. |
| Final license text and author metadata in `atrain.toml` | Before publishing | MIT placeholder committed in P0-3; placeholders must be filled. |
| Final package/binary name and release targets | P7-5 | Binary name is `atrain`. |
| CBOR codec implementation | Post-v1 | Model supports it; not v1 work. |
| Content-addressed cross-shard dedup, embeddings, web UI, sync server, extra adapters | Out of scope | plan §1 non-goals; execution-plan "Later" list. |

## Placeholders that must be filled before publishing

- `[project].repository`, `[author].*` in `atrain.toml` (template committed in P0-3).
- License confirmation (placeholder is MIT).
- LFS hosting/quota decision (see deferred table).

## Web viewer decisions (2026-12-15, phases 0–5)

| # | Decision | Where recorded |
|---|---|---|
| 16 | Web viewer lives in top-level `web_viewer/`; TanStack Start static SPA on Vite 8, TypeScript 7, pnpm, Tailwind 4, Glisse, Jotai + TanStack Query. | doc/web-app-plan.md §6–7, §10 |
| 17 | Core logic reuse: `crates/atrain-wasm` decodes zstd shards and projects query-DB rows (pure Rust, `atrain-core` with `native` feature off). SQLite lives in JS. | doc/research-notes.md §6.1 |
| 18 | SQLite engine: wa-sqlite, vendored and rebuilt with `SQLITE_ENABLE_FTS5` (npm prebuilt lacks FTS5). Runs over MemoryVFS; the DB file is persisted to OPFS by the app. | doc/research-notes.md §6.2–6.3 |
| 19 | GitHub access: no API/auth; `raw.githubusercontent.com` for catalogs + LFS pointers, `media.githubusercontent.com` for LFS shards, `HEAD` resolves default branch. | doc/research-notes.md §6.4 |
| 20 | Query schema mirrored in TypeScript (`web_viewer/src/db/schema.ts`) with a golden CLI-parity test; only intentional deviation is `shards.uncompressed_bytes`. | doc/research-notes.md §6, web_viewer/tests/golden.test.ts |
| 21 | Offline-first sync: shards cached in OPFS as source of truth, `query.db` disposable/rebuildable, Web Locks single-writer per repo across tabs. | web_viewer/src/sync, web_viewer/src/storage |
