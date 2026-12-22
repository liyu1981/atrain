# atrain — Agentic Trajectory Information

Design plan (no implementation yet).

Status: draft v0.4
Scope: a Rust tool with a CLI for automation and a TUI for humans. It ingests local
agent session histories (pi, pi-in-go/PiG, opencode), normalizes them into canonical
records, seals them into immutable zstd-compressed shards, and stores those shards in a
Git repository with Git LFS. A disposable local SQLite DB provides browse/query.

Locked storage decisions:

- Committed shards are zstd-compressed canonical **JSONL** (default) or **CBOR**, not
  SQLite.
- Shards accumulate whole sessions and seal on a size or explicit/manual trigger; there is no
  one-shard-per-session rule.
- SQLite exists only as the local query projection. Scan, seal, archive, merge, and
  browse are separate layers; merge never requires a query DB.

---

## 1. Goals

1. **One durable, queryable archive** of agent trajectories across tools, stored as
   immutable zstd-compressed canonical record shards with a disposable local SQLite
   query layer.
2. **Incremental by default**: a scan only reads what changed since the last scan.
3. **Lossless enough to investigate**: preserve messages, thinking, tool calls, tool
   results, token usage, cost, model changes, timestamps, and session topology.
4. **Safe for Git and LFS**: stable IDs, append-only shards, a tiny line-mergeable
   index, and a guarantee that a commit uploads only new data. Every object stays far
   below GitHub's 2 GB per-file limit.
5. **Two front ends, one core**:
   - `atrain <command>` — scriptable, JSON output, meaningful exit codes.
   - `atrain tui` — browse, search, inspect, scan, and tag.
6. **Privacy-aware**: never ingest credential stores; redact obvious secrets by default.

### Non-goals for v1

- Semantic/vector search or embeddings.
- Replaying sessions into a live agent.
- Hosting a web UI or sync server.
- Perfect reconstruction of every tool-specific side channel.
- Cross-machine real-time sync; Git push/pull is the sync mechanism.

---

## 2. Naming and repository layout

The repository is `atrain` (Agentic Trajectory Information). The tool binary is `atrain`.

Proposed layout in this repository:

```
atrain/
├── Cargo.toml                  # workspace
├── rust-toolchain.toml
├── crates/
│   ├── atrain-core/            # archive, staging, query, adapters, ingest, redaction, git
│   ├── atrain-cli/             # `atrain` binary, clap commands
│   └── atrain-tui/             # ratatui application (library + entry point)
├── doc/
│   ├── plan.md                 # this file
│   ├── execution-plan.md       # phases, tasks, dependencies, gates
│   └── research-notes.md       # observed source formats, sizes, compression tests
├── atrain.toml                 # committed manifest/meta file (human-editable)
├── atrain/                     # all archive data (created by `atrain init`)
│   ├── atrain.index.jsonl      # append-only shard catalog (plain Git, tiny)
│   ├── atrain.sessions.jsonl   # append-only session -> shard catalog (plain Git)
│   ├── annotations.jsonl       # append-only tags/notes (plain Git, tiny)
│   ├── shards/YYYY/MM/<shard>.jsonl.zst   # immutable canonical record shards (Git LFS)
│   │                                      # .cbor.zst when record_codec = "cbor"
│   └── media/                  # optional binary media packs (Git LFS)
│       ├── media.index.jsonl   # append-only media blob -> pack index (plain Git)
│       └── YYYY/MM/<pack>.pack.zst
├── dict/atrain-v1.zdict        # versioned zstd dictionary (~64 KiB, plain Git)
├── .gitattributes              # LFS rules for atrain/shards/ and atrain/media/
├── .gitignore                  # local staging/query/cache, locks, logs
└── fixtures/                   # small, anonymized test inputs
```

Local-only state, always **inside the repository**, never in the user's home directory:

```
<repo_root>/.atrain/
├── staging/                    # canonical records waiting to be sealed
├── query.db                    # SQLite query index + FTS (gitignored, rebuildable)
├── cache/shards/               # optional decompressed shard cache
├── instance.toml               # repo-local instance ID (logs/locks only)
├── locks/
└── logs/
```

Path rules:

- All `.atrain/...` paths in this plan are relative to the **resolved repository root**.
  They are never `~/.atrain`, `~/.config/atrain`, or any other user-level location.
- The repository root is chosen by `--repo <path>`, or by the current Git worktree root
  when the flag is omitted. If no repository root can be resolved, commands that need
  local state fail with a clear error rather than falling back to `$HOME`.
- `.gitignore` must contain `/.atrain/` (and the transient `*.db-wal` / `*.db-shm`
  patterns for local SQLite). Nothing under `.atrain/` is ever committed.
- `instance.toml` is a per-checkout random ID used only for logs, locks, and local
  diagnostics. It is **not** part of archive identity; see section 6.

Notes:

- The committed archive contains **no SQLite**. It is a set of immutable
  zstd-compressed canonical record shards plus a tiny append-only index and session
  catalog. SQLite exists only in `<repo_root>/.atrain/query.db` for browse/query and is
  always disposable.
- Shards accumulate many sessions; they are not one-per-session. See section 8.
- All archive data lives under the `atrain/` directory (shards, catalogs, and media
  packs), keeping the repository root clean; paths are configured in `[archive]`
  of `atrain.toml`. Alternatively, code and data can live in separate repos later;
  all commands take `--repo <path>` and `--index <path>`.
- Because shards are LFS-tracked, code CI must clone with LFS smudge disabled.
  Document `GIT_LFS_SKIP_SMUDGE=1 git clone ...` for contributors who only build.
- Local-only state (staging, query DB, cache, locks, logs, instance ID) lives in
  `<repo_root>/.atrain/` and is gitignored.

---

## 3. Source landscape (summary)

Evidence and samples are in `doc/research-notes.md`.

| Source | Location | Format | Observed scale |
|---|---|---|---|
| pi | `~/.pi/agent/sessions/<project-slug>/*.jsonl` | JSONL, session v3 | 203 files, ~211 MB |
| pi-in-go (PiG) | `~/.pig/agent/sessions/<project-slug>/*.jsonl` | JSONL, session v3 (same schema as pi) | 167 files, ~600 MB |
| opencode | `~/.local/share/opencode/opencode.db` (+ WAL) | SQLite; legacy `session/message/part` **and** `session_v2/session_message/session_part` | ~1.3 GB DB, 377 sessions, 42k messages, 156k parts |

Key facts:

- pi and PiG write the same append-only JSONL event format: `session`, `model_change`,
  `thinking_level_change`, `message`, `context_edit`; message roles include `user`,
  `assistant`, `system`, `toolResult`; content parts include `text`, `thinking`,
  `toolCall`, `toolResult` text, and `image`. Assistant messages carry provider/model,
  usage, cost, stop reason, duration.
- opencode has migration-era duplication. Both old and new table families contain data
  and must be read, deduplicated by external session/message ID.
- opencode's DB may be locked while opencode runs, and recent writes sit in the WAL.
  A naive read-only open can miss data or fail; the adapter must take a consistent
  snapshot.

---

## 4. Architecture

The architecture has four deliberately separate layers: source ingestion, staging,
immutable archive, and derived query. Only the archive is committed.

```
  pi / PiG JSONL ──┐
  opencode SQLite ──┼──▶ adapters ──▶ normalize + stable IDs + redaction
  future sources ──┘                        │
                                            ▼
                              ┌──────────────────────────────┐
                              │ staging: canonical records   │
                              │ <repo>/.atrain/staging       │
                              └──────────────┬───────────────┘
                                             │ accumulate sessions
                                             ▼
                              ┌──────────────────────────────┐
                              │ sealer: size threshold       │
                              │ zstd canonical JSONL/CBOR    │
                              └───────┬──────────────┬───────┘
                                      ▼              ▼
                        atrain/shards/.../*.jsonl.zst   atrain/atrain.index.jsonl
                        + media packs                  atrain/atrain.sessions.jsonl
                                      │
                                      ▼
                              ┌──────────────────────────────┐
                              │ materializer (query layer)   │
                              │ <repo>/.atrain/query.db      │
                              │ SQLite + FTS (disposable)    │
                              └──────────────┬───────────────┘
                                          ┌──┴──────────┐
                                          ▼             ▼
                                    CLI (JSON)      TUI (ratatui)
                                    automation      investigate
```

Merge path: `atrain merge` operates only on shards, the shard index, and the session
catalog. It never needs the query DB. A temporary query DB can be materialized for
human inspection of a merge, but it is not part of the archive.

### Crates and responsibilities

- `atrain-core`
  - `model`: canonical record structs and enums.
  - `sources`: adapter trait, discovery, version detection.
  - `ingest`: scan orchestration, cursors, staging writes, idempotent session upsert.
  - `archive`: canonical JSONL/CBOR codec, shard header/footer, logical/file hashes,
    shard reader/writer, media pack reader/writer.
  - `seal`: accumulation policy, size thresholds, session-boundary rules.
  - `catalog`: `atrain.index.jsonl` and `atrain.sessions.jsonl` parsing, lookup,
    append-only updates, merge.
  - `query`: SQLite schema/migrations, materialization from shards, FTS, queries.
  - `redact`: secret patterns and replacement.
  - `git`: LFS checks, size preflight, commit/push workflow.
- `atrain-cli`
  - clap command tree, human and `--json` output, exit codes.
- `atrain-tui`
  - ratatui views, background scan/seal worker, search, session detail, stats.
- `atrain-core` must not depend on TUI or CLI. Both front ends call the same services.

### Dependency direction

```
atrain-cli ──▶ atrain-core
atrain-tui ──▶ atrain-core
```

### Candidate dependencies

`clap` (derive), `ratatui` + `crossterm`, `rusqlite` (bundled SQLite with FTS5),
`serde`/`serde_json`, `ciborium` (optional CBOR), `toml`, `uuid` (v5), `blake3`,
`zstd`, `time` or `chrono`, `anyhow`/`thiserror`, `tracing`/`tracing-subscriber`,
`rayon`, `walkdir`, `globset`, `regex`, `nucleo` (TUI fuzzy filter), `insta`,
`assert_cmd`, `tempfile`, `proptest`.

No async runtime in the core. Scans and seals are CPU/IO-bound; threads plus channels
are simpler and keep the TUI responsive.

---

## 5. Data model: archive records vs query tables

There are two schemas, and they have different jobs:

1. **Archive record model** — canonical, versioned records committed inside shards. This
   is the source of truth. It is format-agnostic and can be serialized as JSONL or CBOR.
2. **Query schema** — SQLite tables in `<repo_root>/.atrain/query.db`, derived from archive records
   for browsing, filtering, full-text search, and stats. It is disposable and never
   committed.

All timestamps are stored as UTC milliseconds, with raw source values preserved in
metadata when the source format is ambiguous. IDs are text and deterministic.

### 5.1 Archive record types

A shard is a sequence of canonical records. Every record has a `type` and a format
version `v`. The sequence starts with a header and ends with a footer.

| Record | Purpose | Key fields |
|---|---|---|
| `shard_header` | Shard format and provenance | `v`, `shard_id`, `record_codec`, `compression`, `dict_version`, `tool_version`, `created_at`, `source_kinds` |
| `session` | One agent session | `id`, `source_id`, `source_kind`, `project_id`, `external_id`, `parent_session_id`, `root_session_id`, `title`, `cwd`, `agent`, `model_provider`, `model_id`, `started_at`, `ended_at`, `tokens`, `cost`, `raw_path`, `raw_hash`, `metadata` |
| `session_event` | Non-message session event | `id`, `session_id`, `seq`, `type`, `timestamp`, `data` (`model_change`, `thinking_level_change`, `context_edit`, compaction, etc.) |
| `message` | One message | `id`, `session_id`, `external_id`, `seq`, `parent_id`, `role`, `timestamp`, `model_provider`, `model_id`, `stop_reason`, `duration_ms`, usage fields, `cost`, `response_id`, `metadata` |
| `part` | Ordered content inside a message | `id`, `message_id`, `session_id`, `seq`, `kind` (`text`/`thinking`/`tool_call`/`tool_result`/`image`/`other`), `text` (normal size), `media_id` (for images), `tool_call_id`, `tool_name`, `arguments`, `is_error`, `duration_ms`, `metadata` |
| `part_chunk` | Ordered chunk of an oversized text/JSON part | `part_id`, `message_id`, `session_id`, `seq`, `chunk_index`, `chunk_count`, `offset`, `text` |
| `media_ref` | Reference to a binary media blob in a media pack | `id` (blake3), `media_type`, `raw_size`, `metadata` (dimensions, etc.). Pack location comes from `media.index.jsonl`. |
| `shard_footer` | End marker and integrity data | `record_count`, `session_count`, `logical_sha256`, `created_at` |

Record ordering is deterministic:

- header first;
- sessions in a stable order (start time, then session ID);
- all records belonging to a session are contiguous and in source order;
- footer last.

A session is never split across shards. Shards are sealed at session boundaries.

Canonical serialization rules:

- JSONL: one canonical JSON object per line, UTF-8, no insignificant whitespace, keys in
  sorted order, trailing newline. Use RFC 8785 JCS as the reference for number/string
  canonicalization.
- CBOR: a CBOR sequence (RFC 8742) of maps in deterministic encoding order
  (RFC 8949), one top-level item per record.
- Fractional values that are not exactly representable (notably cost) are stored as
  decimal strings or integer micro-units so hashing does not depend on float formatting.
- The **logical hash** is blake3 over the uncompressed canonical record bytes, excluding
  the footer. The footer contains that hash. The **file hash** is blake3 over the
  compressed shard bytes. Both are recorded in the index.

### 5.2 Local query schema (SQLite, derived)

The following tables live only in `<repo_root>/.atrain/query.db`. They are rebuilt from shards and
never committed.

| Table | Purpose | Key columns |
|---|---|---|
| `query_meta` | Query schema/tool metadata | `key`, `value` (schema version, last materialized shard, manifest hash) |
| `projects` | Cross-source project identity | `id`, `canonical_key`, `name`, `worktree`, `vcs_remote`, `first_seen`, `last_seen` |
| `sources` | One discovered source instance | `id`, `kind` (`pi`/`pig`/`opencode`), `label`, `root`, `config_hash`, `first_seen`, `last_seen` |
| `sessions` | One agent session | `id`, `source_id`, `project_id`, `external_id`, `parent_session_id`, `root_session_id`, `title`, `cwd`, `agent`, `model_provider`, `model_id`, `started_at`, `ended_at`, `counts`, `tokens`, `cost_usd`, `raw_path`, `raw_size`, `raw_hash`, `shard_id`, `imported_at`, `updated_at`, `metadata_json` |
| `session_events` | Non-message session events | `id`, `session_id`, `seq`, `type`, `timestamp`, `data_json` |
| `messages` | One message | `id`, `session_id`, `external_id`, `seq`, `parent_id`, `role`, `timestamp`, `model_provider`, `model_id`, `stop_reason`, `duration_ms`, usage columns, `cost_usd`, `response_id`, `metadata_json` |
| `parts` | Ordered content inside a message | `id`, `message_id`, `session_id`, `seq`, `kind`, `text`, `media_id`, `tool_call_id`, `tool_name`, `tool_args_json`, `is_error`, `duration_ms`, `metadata_json` |
| `tool_calls` | Query-friendly projection of tool calls | `id`, `session_id`, `message_id`, `call_id`, `name`, `arguments_json`, `result_part_id`, `status`, `is_error`, `started_at`, `finished_at` |
| `media` | Local media reference/availability | `id`, `media_type`, `raw_size`, `pack_path`, `offset`, `cached_path` |
| `shards` | Materialized shard catalog | `id`, `path`, `logical_sha256`, `file_sha256`, `bytes`, `session_first`, `session_last`, `counts_json`, `created_at` |
| `files` | Source incremental cursors | `id`, `source_id`, `path`, `inode`, `size`, `mtime_ns`, `prefix_hash`, `last_offset`, `session_id`, `last_seen` |
| `ingest_runs` | Scan/seal history and reports | `id`, `started_at`, `finished_at`, `command`, `status`, `counts_json`, `error_json` |
| `tags` / `session_tags` | Human organization | `name`, `color`; link table |
| `annotations` | Human notes materialized from `annotations.jsonl` | `session_id`, `message_id` (nullable), `body`, `created_at` |

Large text is expanded into `parts.text` in the query DB so FTS can index it. If the
query DB becomes too large, a future option can store compressed text and rebuild FTS
separately; v1 keeps the query layer simple.

### Search

- FTS5 indexes message text, part text, tool names, and session titles.
- FTS is a **local derived index** in `<repo_root>/.atrain/query.db`; it is never committed.
- `atrain query rebuild` recreates it from shards. `atrain query vacuum` compacts it.
- Browse and query never read the archive directly; they use the query layer. The only
  exception is a direct `atrain show` fallback that locates a shard through the session
  catalog and streams the records for that session.
- No embeddings in v1.

### Why both `parts` and `tool_calls`

`parts` preserves exact ordering and content fidelity. `tool_calls` is a derived,
indexed projection for common queries (`failed tools`, `bash calls`, `duration`,
`tool usage by model`). It is rebuilt from archive records and can be dropped.

### Raw escape hatch

Every session records `raw_path`/`raw_hash`, and every record carries metadata. The
original JSONL files are not duplicated into the archive. For opencode, `opencode.db`
remains the raw source. Media is stored in separate pack files and referenced by hash.

---

## 6. Identity, dedup, and incrementality

### Stable identity

- `local_instance_id`: random per checkout, stored in
  `<repo_root>/.atrain/instance.toml`; used only for logs, locks, and local diagnostics.
  It is never part of an archive ID.
- `source_id = uuidv5("atrain/source", kind + canonical_root)`. This is intentionally
  machine-independent, so cloning or moving the archive does not change source identity.
- `session_id = uuidv5("atrain/session", source_id + external_session_id)`. If the
  source has no ID, derive from stable path + start time.
- `message_id = uuidv5("atrain/message", session_id + external_message_id)`, falling
  back to `(session_id, seq)`.
- `part_id = uuidv5("atrain/part", message_id + seq + kind)`.
- `tool_call_id` preserves the provider call ID but is scoped by session.
- `media_id = blake3(content)`.
- The archive is append-only: sealed shards are immutable, and staging is idempotent by
  stable session/message/part IDs. Re-scanning replaces a staged session fragment, and
  materializing the same shard twice is a no-op.

### Content hashes

- `session_hash`: blake3 over the canonical records for one session. Used to skip
  unchanged sessions and to detect duplicate sessions during merge.
- `shard_logical_sha256`: blake3 over the uncompressed canonical record stream
  (excluding the footer). This is the stable content hash of a shard.
- `shard_file_sha256`: blake3 over the compressed shard bytes, recorded for LFS/file
  verification.
- Per-source-file `prefix_hash` detects rewrites/truncations.
- Source session `raw_hash` provides a cheap "nothing changed" fast path.

### JSONL incremental algorithm

1. Enumerate files with `walkdir` and source-specific globs.
2. Compare `(size, mtime_ns, inode, prefix_hash)` with the cursor state.
   - unchanged → skip;
   - same prefix and larger size → parse from `last_offset` (never past the last
     complete newline);
   - otherwise → full reparse of that session.
3. Parse line-by-line, streaming; never load a whole file.
4. Convert to canonical archive records and write a per-session staging fragment
   (`<repo_root>/.atrain/staging/sessions/<session_id>.jsonl` or `.cbor`). Replacing a fragment is
   atomic (temp file + rename).
5. Update the source cursor only after the staging fragment is committed.
6. A partial final line leaves the cursor before it.
7. Sealing later groups complete staged sessions into immutable shards. Scanning never
   creates a Git object.

### opencode incremental algorithm

- Discover both table families and pick a unified external session ID. Prefer `_v2`
  rows when both exist, but read fields that only exist in the legacy row if needed.
- Cursor per table using `time_updated` high-water marks with an overlap window
  (e.g. 60 s) to catch late writes. Periodically (e.g. daily or `--full`) reconcile.
- Snapshot mode: open the live DB read-only with a busy timeout; if locked, use
  SQLite's backup API or copy `opencode.db` + `-wal` + `-shm` to a temp directory and
  read the copy. Never write to opencode's DB.
- Never ingest credential/account/auth tables.

### Deletions

Sources may prune sessions. Default behavior is archival: atrain does not delete archive
records when the source disappears. `atrain scan --prune-missing` records `missing_at`
in the query layer and session catalog instead of deleting. Hard deletion of committed
shards is an explicit, history-rewriting operation and is not part of normal operation.

---

## 7. Source adapters

Trait shape (conceptual):

```
trait SourceAdapter {
    fn kind(&self) -> SourceKind;
    fn discover(&self) -> Result<Vec<DiscoveredSession>>;
    fn read_session(&self, d: &DiscoveredSession) -> Result<SessionFragment>;
}
```

A `SessionFragment` is an ordered stream of canonical archive records for one session
(plus any media references). Adapters never write shards, query tables, or Git.

- Adapter selection is driven by `atrain.toml` and well-known default paths.
- Unknown source schema versions are quarantined with a clear error in `ingest_runs`,
  never silently dropped.
- Adapters are read-only and side-effect free.

### `pi-jsonl` (pi + PiG)

- Discovers `~/.pi/agent/sessions/*/*.jsonl` and `~/.pig/agent/sessions/*/*.jsonl`.
- Distinguishes `pi` and `pig` by root/path and records the source kind.
- Parses session v3 event types. Unknown event types become `session_event` records
  with raw JSON.
- Tool results become canonical `part` records; images become `media_ref` records plus
  a blob in a media pack; oversized text becomes ordered `part_chunk` records.
- Usage/cost maps directly to message fields; fractional cost is stored as a decimal
  string/micro-units for deterministic hashing.
- Project slug directory (`--home-yli-atrain--`) is a hint only; the authoritative
  project is the `cwd` recorded in the session header, canonicalized via Git remote if
  available.

### `opencode-sqlite`

- Reads `~/.local/share/opencode/opencode.db` (path configurable).
- Supports legacy and v2 schema in one pass; detects table presence.
- Maps `project` → canonical project identity; `session(_v2)` → `session` records;
  `message`/`session_message` → `message` records; `part`/`session_part` → `part`
  records. The SQLite query projection is produced later by the materializer.
- Derives tool calls from parts and preserves `call_id`.
- Optional: attach `storage/session_diff/*.json` summaries if configured.
- Handles locked/live DB as described above.

### Future adapters

`claude-code`, `codex`, and anything else can be added behind the same trait. The
canonical record model should not need changes for another JSONL/SQLite chat source.

---

## 8. Archive format, compression, and Git LFS

**In one sentence:** committed shards are zstd-compressed canonical record streams, not
SQLite; SQLite is only the disposable local query layer. Shards accumulate complete
sessions until a size trigger or explicit seal, then are sealed and uploaded once.

### 8.1 The constraints

- GitHub's largest LFS object is **2 GB**. That is a hard ceiling, not a target.
- LFS quota is consumed by **every distinct object**, not by the logical data. LFS
  deduplicates identical bytes, but a rewritten archive file is a new object even if 99%
  of its content is unchanged.
- Free GitHub LFS is small (currently 1 GB storage and 1 GB/month bandwidth; paid tiers
  are larger — verify before relying on a number). A 300 MB archive committed daily
  exhausts that immediately.
- Most agent history is text and compresses very well. Images are already compressed and
  do not.
- Git must never need to merge a large binary.

So the design goal is not just "keep each file under 2 GB". It is: **never rewrite and
re-upload old data, and keep every committed object far below the limit.**

### 8.2 Measured compression on this machine

Measured with zstd 1.5.5 on the current corpus:

| Input | Raw | zstd 1 | zstd 3 | zstd 9 | zstd 19 |
|---|---:|---:|---:|---:|---:|
| pi JSONL (all sessions) | 210.9 MB | 51.5 MB (4.1x) | 44.4 MB (4.8x) | 38.0 MB (5.5x) | 33.6 MB (6.3x, ~100 s) |
| PiG JSONL (all sessions) | 627.6 MB | — | 313.5 MB (2.0x) | 297.2 MB (2.1x) | — |
| opencode.db | 1.29 GB | 266 MB | 193 MB (6.7x) | 147 MB (8.8x) | — |

Details that change the design:

- PiG's poor ratio is almost entirely images: 866 embedded images, 316.7 MB of base64
  (237.5 MB decoded), 846 unique images (226.9 MB). zstd on the decoded image bytes is
  only 1.05x because PNG/JPEG are already compressed. Decoding base64 alone saves ~25%
  before any compression.
- opencode contains ~520 MB of unique patch/diff text and ~219 MB of tool parts.
  It compresses well, but the 79 MB single-message outliers prove that individual
  payloads cannot be treated as small rows.
- Per-session JSONL compression is close to whole-corpus compression (46.5 MB vs
  44.4 MB for pi), so a single compressed stream per shard is efficient.
- A 64 KiB zstd dictionary improved compression of 64 KiB samples by about 15%
  (1.35 MB → 1.15 MB) — useful for small shards and small records.
- A reasonable archive is **~450–500 MB compressed with images**, and roughly
  **150–250 MB without**. That fits under 2 GB, but it is far too large to re-upload on
  every scan.

### 8.3 Decision: record shards, not SQLite shards

SQLite is excellent at browse/query. It is a poor archival and Git-LFS format because
of page/index overhead, schema coupling, and non-deterministic file bytes. The committed
archive therefore uses canonical record streams.

| Format | Size | Deterministic hash | Schema evolution | Direct SQL | Verdict |
|---|---|---|---|---|---|
| SQLite shard, normalized rows | Medium–large | Poor (page layout) | Hard | Yes | Reject for archive |
| SQLite shard, one session blob per row | High | Poor | Medium | Partial | Reject for archive |
| **zstd canonical JSONL shard** | **Best** | **Yes (logical hash)** | **Easy** | No | **Default** |
| **zstd canonical CBOR shard** | **Best/smaller** | **Yes** | **Easy** | No | **Optional codec** |
| Per-session compressed files | High file count | Yes | Easy | No | Reject as shard unit |
| Parquet/custom binary | Small | Yes | Hard | No | Reject (complexity) |

Decision:

- Committed shards are **zstd-compressed canonical JSONL** by default.
- **CBOR** is an optional codec using the same logical record schema. It supports native
  byte strings and is more compact, at the cost of readability. It can be enabled per
  archive; shards record their codec in the header.
- SQLite exists only in `<repo_root>/.atrain/query.db`. It is derived, disposable, and never
  committed.
- Media is stored separately as binary packs, never base64 inside JSONL.

### 8.4 Separation of concerns: four layers

| Layer | Location | Format | Committed? | Mutable? | Responsibility |
|---|---|---|---|---|---|
| Source | agent stores | pi/PiG JSONL, opencode SQLite | Read-only | Source-owned | Raw evidence |
| Staging/ingest | `<repo_root>/.atrain/staging/` + local cursor state | canonical JSONL/CBOR session fragments | No | Yes | Accumulate parsed sessions |
| Archive | `atrain/shards/`, `atrain/media/`, shard index, session catalog, media index | zstd canonical records, binary media packs | Yes (LFS + plain Git) | **No** (append-only) | Durable history |
| Query | `<repo_root>/.atrain/query.db` | SQLite + FTS | No | Yes (derived) | Browse/search/stats |

Rules:

- The archive code path must not depend on SQLite.
- The query code path must never write archive data.
- `scan` may only write staging and local cursor state; it cannot commit.
- `seal` may only read staging and write new archive shards; it does not query.
- `merge` operates on shards, the shard index, and the session catalog only. It does not
  require a query DB.
- Browse/query uses the query DB only. A direct `show` fallback may stream one shard,
  but it does not create a second query implementation.

Data flows:

```
scan:      source ──▶ adapters ──▶ <repo>/.atrain/staging/sessions/<id>.jsonl
seal:      staging ──▶ shard .jsonl.zst + index line + session catalog line
save:      seal (if policy triggers) ──▶ git commit shards/index/catalog
sync:      git/LFS ──▶ verify shards ──▶ materialize query.db
browse:    query.db ──▶ CLI/TUI
merge:     shards + index + session catalog ──▶ merged archive
```

### 8.5 Shard format

```
shards/2026/12/2026-12-10T01-04-55Z-<machine8>-0001.jsonl.zst
shards/2026/12/2026-12-10T01-04-55Z-<machine8>-0002.jsonl.zst
```

- Shard IDs are time-ordered and machine-scoped. They are not session IDs, and there is
  no one-shard-per-session rule.
- The file is a single zstd stream of canonical records:
  `shard_header`, one `session` record, all its `session_event`/`message`/`part`/
  `part_chunk`/`media_ref` records, the next session, …, `shard_footer`.
- JSONL: one canonical JSON object per line. CBOR: one CBOR item per record.
- Record order is deterministic: header, sessions sorted by `(started_at, session_id)`,
  records in source order, footer.
- A session is never split across shards. If a session is larger than the 256 MiB
  uncompressed accumulation trigger, it gets a dedicated shard and is reported as
  oversized.
- The footer contains counts and the logical hash. The index stores both the logical
  hash (uncompressed canonical bytes, excluding footer) and the file hash (compressed
  bytes).
- Large text is split into `part_chunk` records above `max_record_bytes` so a single
  line/item stays bounded. Chunks are ordered and reassembled by the materializer.
- Media is referenced by hash; pack location and offsets live in `media.index.jsonl`.
  No image bytes live in the record stream.

### 8.6 Accumulation and sealing

Scanning and publishing are decoupled. Staging accumulates complete sessions across
scans until a seal trigger fires.

Seal triggers:

| Trigger | Default | Purpose |
|---|---|---|
| Uncompressed staged bytes | 256 MiB | Primary accumulation limit |
| Explicit `atrain seal` | — | Manual flush |
| `atrain save --seal` | — | Force seal before commit |
| `atrain seal --max-sessions N` | — | Testing/small-archive convenience |

Seal policy is **size-only** in v1. There is no background age trigger; a user who wants
to publish a small archive runs `atrain seal` or `atrain save --seal` explicitly. This
avoids surprising LFS objects from a timer while still preventing an ever-growing hot
shard.

Post-seal checks:

| Check | Default | Action |
|---|---|---|
| Compressed shard size | 64 MiB soft | Advisory; log if exceeded |
| Compressed shard size | 256 MiB hard | Split the session set and retry |
| Compressed shard size | 512 MiB absolute | Refuse; report the offending session |

Sealing algorithm:

1. Read staged session fragments in stable order and sum their uncompressed canonical
   record bytes.
2. Start a new shard. Add whole sessions until the next session would exceed the 256 MiB
   uncompressed trigger.
3. If adding a session would cross the trigger and the shard is non-empty, seal the
   current shard and start a new one.
4. If one session alone exceeds the uncompressed trigger, put it alone in its own shard.
   A session is never split across shards.
5. Compress the shard. If it exceeds the 256 MiB hard cap, reduce the session set and
   retry. If a single session cannot fit under the hard cap, sealing fails with a clear
   error; nothing is silently truncated.
6. Write the shard to a temp file, fsync, compute hashes, verify header/footer and
   record counts, then rename into place.
7. Append one line to `atrain.index.jsonl` and one line per session to
   `atrain.sessions.jsonl`.
8. Remove the sealed fragments from staging. On any failure, no index line is appended
   and the temp shard is discarded.

`atrain scan` only stages. `atrain seal` creates shards. `atrain save` seals if a trigger
has fired (or `--seal` is given) and commits. `atrain commit` commits already-sealed
shards without scanning. This keeps small saves local and makes LFS uploads proportional
to new archive data.

### 8.7 Compression and canonicalization

- **One zstd stream per shard**, level 9 at seal time. A shard is written once; level 9 is
  cheap at 64 MB and captures most of the available ratio.
- Long-distance matching (`--long=27`) for large repeats and diffs.
- Versioned zstd dictionary (`dict/atrain-v1.zdict`, 64–112 KiB) for small shards and
  small records. The shard header records the dictionary version/hash; reading fails
  cleanly if the dictionary is missing.
- JSONL canonicalization: UTF-8, sorted keys, no insignificant whitespace, one object
  per line, trailing newline. Use RFC 8785 JCS as the reference for strings/numbers.
- CBOR canonicalization: deterministic encoding order per RFC 8949, CBOR sequence per
  RFC 8742.
- Costs and other fractional values that are not exactly representable are stored as
  decimal strings or integer micro-units, not binary floats, so hashes do not depend on
  float formatting.
- No FTS, no SQLite, and no derived indexes in the archive. Those are rebuilt locally.
- No base64 media. Binary media lives in media packs.
- Level 19 cold recompression is an explicit `atrain shard repack --cold` operation, not
  a default; it creates new LFS objects and is reported as such.

### 8.8 Large payloads, media, and dedup

- Text/JSON above `max_record_bytes` (default 8 MiB) is split into ordered `part_chunk`
  records. This bounds parser memory and keeps one pathological line from dominating a
  shard. Chunks are not separately compressed; the whole shard is one zstd stream.
- Cross-shard content-defined dedup is **not** part of v1. Whole-shard zstd already
  captures repeated keys and nearby repeats. A future content-addressed chunk store can
  be added without changing the record model.
- Media is stored in binary packs:
  - `media/YYYY/MM/<pack_id>.pack.zst`
  - deterministic header + length-prefixed blobs, zstd-compressed;
  - `media.index.jsonl` maps `blake3` → pack path, offset, stored length, media type,
    raw size, dimensions;
  - pack target 64 MiB, hard cap 256 MiB;
  - duplicate blobs within a pack are stored once;
  - `store_images = "separate"` (recommended) or `"none"`.
- Never base64 images inside JSONL: that adds 33% before compression. If CBOR is enabled,
  native byte strings are possible, but separate media packs are still preferred so the
  core archive remains small and media can be fetched selectively.
- opencode's 79 MB `summary.diffs` payloads are split into `part_chunk` records and
  compressed as part of the shard stream.

### 8.9 LFS rules and preflight

`.gitattributes` (conceptual):

```
/atrain/shards/**/*.jsonl.zst filter=lfs diff=lfs merge=lfs -text
/atrain/shards/**/*.cbor.zst  filter=lfs diff=lfs merge=lfs -text
/atrain/media/**/*.pack.zst   filter=lfs diff=lfs merge=lfs -text
```

Never LFS-track `atrain.toml`, `atrain.index.jsonl`, `atrain.sessions.jsonl`,
`annotations.jsonl`, the dictionary, docs, or code.

`atrain git check` and `atrain save` must:

- refuse any shard/media pack above the hard cap (default 256 MB, absolute 512 MB);
- verify both file hash and logical hash against the index before staging;
- verify header/footer, record counts, and that no session is split;
- verify zstd framing and dictionary version;
- verify LFS is installed and the paths are tracked;
- verify no SQLite/db/WAL/SHM/temp files are staged;
- refuse to overwrite an existing shard path;
- do nothing when staging is empty and no sealed shard is waiting to commit.

### 8.10 Catalogs, materialization, and queries

Archive catalogs are plain-text and append-only:

- `atrain.index.jsonl` — one line per data shard: `shard_id`, path, codec, dict version,
  logical hash, file hash, bytes, session range, counts, created_at.
- `atrain.sessions.jsonl` — one line per session: `session_id`, shard path, source kind,
  project, title, started/ended, model, counts, `session_hash`. This lets `ls` and a
  direct `show` work without materializing the whole archive.
- `annotations.jsonl` — append-only tags and notes.
- `media.index.jsonl` — one line per media blob: hash, pack path, offset, stored length,
  media type, raw size, dimensions.

Materialization:

- `atrain sync`: fetch LFS shards, verify them, apply new shards to `<repo_root>/.atrain/query.db`.
- Applying a shard is idempotent by stable IDs and by applied-shard tracking.
- `atrain query rebuild`: delete the query DB and replay all shards.
- `atrain query vacuum`: compact the local query DB.
- `atrain cache prune`: remove decompressed shard copies and optionally the query DB;
  everything is recoverable from LFS.

Browse/query:

- `atrain ls` uses the session catalog, or the query DB when filters/tags are needed.
- `atrain search`, `atrain stats`, and the TUI read the query DB.
- If the query DB is missing or stale, browse/query commands auto-materialize it from
  new shards before reading. `--no-auto-materialize` requires an explicit `atrain sync`
  or `atrain query rebuild` instead.
- `atrain show <session>` prefers the query DB; if it is absent or stale, it locates the
  shard through `atrain.sessions.jsonl` and streams only that shard.
- `atrain search` builds/uses local FTS. On a fresh clone the first build may take
  minutes; it is local and one-time per shard.

### 8.11 Single-writer operation and merge recovery

v1 assumes **one writer at a time**. Append-only shards mean a second machine will not
corrupt the archive, but multi-machine operation is not a v1 goal.

- Normal operation uses `<repo_root>/.atrain/locks` and one `save`/`sync` process.
- `atrain.index.jsonl` and `atrain.sessions.jsonl` are plain text, so a Git conflict can
  be repaired with `atrain index merge` as a recovery tool.
- `atrain merge <repo>` can import another archive's shards and catalogs, but it is a
  recovery/optional path, not part of the normal workflow.
- If duplicate sessions appear, the materializer compares `session_hash` and keeps the
  newest/most complete version; conflicts are reported, not silently dropped.
- No SQLite merge, no `git checkout --ours/--theirs`, and no LFS file locking are
  required.
- If human inspection of a merge is needed, materialize a temporary query DB and discard
  it.

### 8.12 Size budget and expected history growth

Current corpus projection:

| Component | Estimated compressed size |
|---|---:|
| pi text/JSON | ~35–45 MB |
| PiG text/JSON (excluding images) | ~40–70 MB |
| PiG images (separate media) | ~227 MB |
| opencode | ~150–200 MB |
| **Total, with images** | **~450–500 MB** |
| **Total, without images** | **~150–250 MB** |

At the 64 MB compressed target this is roughly 3–8 data shards for the current corpus,
plus media packs. Because shards accumulate, a daily scan usually creates **no** LFS
object until the 256 MiB trigger fires; `atrain save --seal` is available for workflows
that want one commit per day.

If the archive later grows beyond a comfortable budget, options in order are:

1. `store_images = "none"` or move media to a separate repository.
2. Enable CBOR if profiling shows a meaningful size win over JSONL.
3. Repack old small shards into larger ones **once**, accepting one-time LFS cost.
4. Move the archive to a paid LFS tier or a separate object store while keeping the same
   shard/index abstraction.

### 8.13 Rejected alternatives (and why)

- **SQLite shards with normalized rows**: page/index overhead, schema coupling, and
  non-deterministic file bytes; queryability is already provided by the local query DB.
- **SQLite shards with session blobs**: still non-deterministic and schema-bound, with
  little benefit over canonical records.
- **One shard per session**: too many LFS objects and too much per-object overhead; the
  archive accumulates sessions into shards.
- **Per-payload LFS objects or a global content-addressed chunk store**: maximum dedup,
  but thousands of objects and complex GC. Deferred.
- **Whole-archive zstd snapshots**: excellent ratio, terrible churn.
- **Parquet/Arrow**: columnar analytics is a poor fit for ordered, nested chat records
  and adds a large dependency.
- **Custom binary format**: best size/speed, worst maintenance and archival transparency.
- **Separate data repo / skip-smudge as the only fix**: operational mitigation, not an
  architecture.

---

## 9. Metadata manifest (`atrain.toml`)

Human-editable, committed, small. It describes the archive, not the data. The local
query DB stores a hash of this file and of the catalogs so `atrain doctor` can detect
drift.

```toml
manifest_version = 1

[project]
name = "atrain"
description = "Agentic Trajectory Information"
repository = "https://github.com/<owner>/atrain"
license = "MIT"

[[authors]]
name = "..."
email = "..."
hash = "<blake3(name|email)[:8]>"

[tool]
schema_version = 1
min_version = "0.1.0"
created_at = "2026-12-10T00:00:00Z"

[archive]
shard_dir = "atrain/shards"
media_dir = "atrain/media"
index_file = "atrain/atrain.index.jsonl"
sessions_file = "atrain/atrain.sessions.jsonl"
annotations_file = "atrain/annotations.jsonl"
record_codec = "jsonl"          # "jsonl" | "cbor"
compression = "zstd"
zstd_level = 9
zstd_long = 27
dictionary = "dict/atrain-v1.zdict"

[seal]
shard_target_uncompressed_bytes = 268435456   # 256 MiB accumulation trigger
shard_target_compressed_bytes = 67108864      # 64 MiB soft LFS target
shard_hard_max_bytes = 268435456              # 256 MiB hard cap
commit_absolute_max_bytes = 536870912         # 512 MiB; refuse above this
seal_policy = "size"           # "size" | "manual"
max_record_bytes = 8388608     # split larger text into part_chunk records
payload_chunk_bytes = 4194304

[media]
store_images = "separate"      # "separate" | "none"
pack_target_bytes = 67108864
pack_hard_max_bytes = 268435456

[query]
query_db = ".atrain/query.db"       # relative to repo root
staging_dir = ".atrain/staging"    # relative to repo root
cache_dir = ".atrain/cache"        # relative to repo root
fts = "local"

# Sources are per-committer, keyed by committer hash blake3(name|email)[:8].
# `atrain init` registers the initializing git user; `atrain register` adds
# other committers. There are no shared top-level sources.
[sources.<hash>.pi]
enabled = true
root = "~/.pi/agent/sessions"
extra_roots = []          # legacy session stores adopted into this repo
                          # regardless of cwd (e.g. a pre-rename project dir)

[sources.<hash>.pig]
enabled = true
root = "~/.pig/agent/sessions"

[sources.<hash>.opencode]
enabled = true
db = "~/.local/share/opencode/opencode.db"
extra_roots = []            # legacy session cwd roots adopted regardless of cwd
snapshot = "auto"           # "auto" | "backup-api" | "copy"

[privacy]
redact = true
extra_patterns = []
store_home_paths = true

[git]
lfs = true
auto_push = false
commit_prefix = "atrain: "
```

Rules:

- All relative paths in `[archive]`, `[seal]`, `[media]`, and `[query]` are resolved
  against the repository root.
- Local-state paths in `[query]` must stay under `<repo_root>/.atrain/`; absolute paths
  and `~/.atrain` are rejected so the tool never creates user-level state.
- `atrain.toml` is the only committed config. Local overrides go in
  `<repo_root>/.atrain/config.toml` (gitignored) and are merged on top.
- Scan statistics, counts, and last-run times live in the local query DB or in
  `atrain/atrain.index.jsonl`, not in the manifest, to avoid churn.
- `atrain init` writes the manifest, `.gitattributes`, `.gitignore`, the empty catalogs,
  and the local staging/query directories. `--git-lfs` runs `git lfs install` and tracks
  `atrain/shards/` and `atrain/media/`.
- `[sources.<hash>.<kind>].extra_roots` declares additional session-store roots (or
  subdirectories of `root`) whose sessions are adopted into this repo regardless of their
  cwd — for legacy stores such as a project's pre-rename session directory. Point them at
  the specific legacy directory, not a whole shared store. For opencode, whose single
  SQLite database holds every project, `extra_roots` names session cwd roots to adopt.
  Files skipped by the foreign-directory prefilter carry no cursor and are picked up on
  the next scan; if a file was instead skipped by the scope check (cursor already
  advanced), run `atrain cursors reset` once. opencode folds `extra_roots` into its
  database cursor fingerprint, so changing them re-maps an unchanged database.
- Sources are strictly per-committer: `[sources.<hash>.<kind>]` (hash =
  `blake3(name|email)[:8]`), with no shared top-level defaults. `atrain init` registers
  the initializing git user with default sources; `atrain register` adds further
  committers (idempotently, appending to `atrain.toml`). `scan`/`seal` act as the current
  git user (`GIT_AUTHOR_*` env, else `git config user.name`/`user.email`) and fail with a
  registration hint when that identity is not registered; `--author-hash <hash>` overrides
  per invocation. One shared manifest can describe every committer's session stores.

---

## 10. CLI surface

Global flags: `--repo <path>`, `--index <path>`, `--query-db <path>`, `--no-auto-materialize`, `--json`,
`--quiet`, `--verbose`, `--no-color`, `--yes`.

### Core commands

| Command | Behavior |
|---|---|
| `atrain init` | Create manifest, LFS rules, gitignore, empty catalogs, staging dir, and an empty query DB. `--git-lfs` runs `git lfs install`/track. |
| `atrain scan` | Incremental ingest into `<repo_root>/.atrain/staging` and local cursor state. `--source pi,pig,opencode`, `--full`, `--since <time>`, `--project <name>`, `--limit-sessions N`, `--dry-run`, `--jobs N`, `--prune-missing`, `--author-hash <hash>`, `--json`. Never commits. |
| `atrain register` | Register the current git user (or `--name`/`--email`) as an author with their default session sources in `atrain/atrain.toml`. Idempotent. `--pi-root`/`--pig-root` customize the store roots. |
| `atrain seal` | Seal staged sessions into one or more immutable shards, append index + session catalog lines, verify size/hash/footer. `--max-sessions N`, `--author-hash <hash>`, `--force`, `--dry-run`. |
| `atrain save` | Seal if a policy trigger fires (or `--seal`) and commit. `--message`, `--push`, `--dry-run`. No-op when staging is empty and nothing is uncommitted; reports staged bytes if below the seal threshold. |
| `atrain commit` | Commit already-sealed shards/index/catalog without scanning or sealing. |
| `atrain sync` | Fetch LFS shards, verify them, merge catalogs, apply new shards to the query DB. |
| `atrain status` | Manifest/index health, per-source cursors, staged vs sealed bytes, shard count, query/cache size, LFS state, projected archive growth. |
| `atrain doctor` | Check versions, manifest/index hashes, repo-root resolution, `.atrain` placement/gitignore, LFS installation/tracking, shard sizes vs caps, header/footer validity, query DB state, source paths. `--fix` for safe repairs. |
| `atrain verify` | Verify shard file/logical hashes, header/footer/counts, no split sessions, media pack hashes, catalog consistency. |
| `atrain migrate` | Apply archive/query schema migrations (`--to`, `--dry-run`). |

### Investigate (query layer only)

| Command | Behavior |
|---|---|
| `atrain ls` | List sessions from the session catalog or query DB with filters (`--source`, `--project`, `--model`, `--after`, `--before`, `--tag`, `--limit`). |
| `atrain show <session>` | Timeline of messages/tool calls. `--format text|json|jsonl|markdown`, `--no-thinking`, `--tool-results`. Prefers the query DB; fallback streams the owning shard. |
| `atrain search <query>` | Local FTS with filters, snippets, ranking. `--build-index`, `--no-cache`, `--json`. |
| `atrain stats` | Rollups by source/project/model/day: sessions, messages, tokens, cost, tool usage. `--archive` reports shard/media/compression sizes and LFS growth. |
| `atrain export` | Export one session or a filtered set. `--out`, `--format md|json|jsonl`, `--canonical` for archive-identical records. |
| `atrain tag` | Add/remove/list tags; `atrain annotate`; both append to `annotations.jsonl`. |
| `atrain diff <a> <b>` | Compare two sessions' turn/tool structure (useful for regressions). |

### Archive maintenance

| Command | Behavior |
|---|---|
| `atrain shard ls` | List shards with size, session range, codec, counts, and LFS status. |
| `atrain shard verify` | Check zstd framing, header/footer, logical/file hashes, per-file size caps, and session-boundary integrity. |
| `atrain shard repack` | Optional one-time merge of small shards or cold recompression. Explicitly reports the LFS cost; never automatic. |
| `atrain media ls` / `media verify` | List media packs and verify blob hashes/index entries. |
| `atrain index merge` | Merge conflicting shard-index and session-catalog lines, dedupe by shard hash/session ID, sort deterministically. |
| `atrain catalog rebuild` | Rebuild `atrain.sessions.jsonl` and the shard index from sealed shards. |
| `atrain query rebuild` | Delete and rebuild `<repo_root>/.atrain/query.db` + FTS from all shards. |
| `atrain query vacuum` | Compact the local query DB. |
| `atrain cache prune` | Remove decompressed shard cache and optionally the query DB; data stays recoverable from LFS. |
| `atrain merge <repo>` | Import another archive's shards and merge catalogs. Does not require a query DB. |
| `atrain restore <backup>` | Swap the query DB from a backup after verification. |

### Git / automation

| Command | Behavior |
|---|---|
| `atrain git save` | Alias for `atrain save` with full Git preflight; scan unless `--no-scan` → seal if triggered (or `--seal`) → verify → stage shards/index/catalog/annotations → commit. |
| `atrain git sync` | Lock → pull (LFS) → merge catalogs if needed → materialize → scan → save → push. Intended for cron/CI. |
| `atrain git check` | Verify every committed shard is present, tracked, under the size cap, and hashes match the catalogs; no SQLite/WAL/SHM/temp files staged. |
| `atrain hook install` | Optional git hooks (pre-commit: no SQLite/WAL/temp, size preflight; pre-push: nothing unsealed). |

### Exit codes and machine output

- `0` success (including "no new sessions" and "nothing to seal").
- `1` runtime/IO/parse failure.
- `2` usage/config error.
- `3` integrity/verification failure.
- `4` Git/LFS precondition failure.
- `5` seal aborted because a session/shard exceeds the hard cap.
- `--json` emits a stable envelope: `{ "ok": bool, "command": ..., "data": ..., "warnings": [...], "errors": [...] }`.
- Progress goes to stderr; JSON goes to stdout.

---

## 11. TUI design

Launch with `atrain tui` (and `atrain` with no args if stdin/stdout is a TTY).

### Views

1. **Dashboard / Status**
   - Archive size: sealed shards, media packs, staged sessions/bytes, query DB/cache.
   - Next seal trigger and estimated compressed size.
   - Session/message/tool counts, tokens/cost totals, projected LFS growth.
   - Source health, last scan, last seal, last commit; stale-source and "unsealed data"
     warnings.
   - Recent scans/errors and shard-size warnings.
2. **Sessions list**
   - Columns: source, project, title, model, started, duration, messages, cost.
   - Filters: source, project, model, date range, tag, text search.
   - Fuzzy filter (`nucleo`) and sortable columns.
3. **Session detail**
   - Virtualized timeline (only visible rows rendered) of user/assistant messages,
     thinking, tool calls, tool results.
   - Collapse/expand thinking, tool args, tool results; toggle truncation.
   - Token/cost badges; model changes inline; error highlighting for failed tools.
   - Canonical record/JSON inspector pane for fidelity checks.
4. **Search**
   - FTS query with highlighted snippets; jump to the matching message.
   - Recent queries; filters inherited from the session list.
   - Builds/uses the local query DB FTS cache with progress.
5. **Scan / Seal**
   - Choose sources, incremental/full, dry-run.
   - Live progress (files, sessions, bytes, rows/s), per-source errors, cancel.
   - Shows the seal threshold and staged bytes; **Seal now** creates a shard, **Save to
     Git** commits it. Never auto-pushes.
   - Post-scan report with staged/sealed/compressed byte counts.
6. **Stats**
   - Rollups by day/source/project/model; tool usage; cost; activity heatmap.
   - Compression ratio, shard/media budget, and LFS growth view.
7. **Maintenance / Doctor**
   - Verify shards/media, rebuild query DB, prune cache, LFS state, schema version, logs.
   - Repack is offered with an explicit "this rewrites LFS objects" warning.
8. **Help / keymap** overlay.

### Keybindings (vim-like, discoverable)

- `j/k` move, `g/G` top/bottom, `h/l` back/forward, `Tab` switch panes.
- `/` search, `f` filters, `Enter` open, `Esc` back.
- `s` scan dialog, `S` seal now, `Ctrl-s` save/commit, `r` refresh, `t` tag, `n` annotate.
- `e` export, `y` copy ID/JSON, `?` help, `q` quit.
- Every keybinding appears in a help overlay and in `atrain tui --print-keys`.

### Concurrency

- UI thread only renders.
- Background worker thread runs scan/seal/materialize/verify/export and sends progress
  events over a channel; `Esc` sets a cancellation flag checked at safe points.
- Browse/query reads `<repo_root>/.atrain/query.db` or streams one shard for a direct `show`
  fallback. Scan writes only staging; seal writes only new archive files; materialize
  writes only the query DB.
- Sealing and committing are exclusive: one writer, held under `<repo_root>/.atrain/locks`.
- The query DB and cache are never committed.

### UX details

- Respects `NO_COLOR` and a configurable theme; works on 80x24.
- Long content is truncated for display, never in storage.
- Errors are non-modal toasts plus a log pane; nothing is silently swallowed.
- TUI preferences are local (`<repo_root>/.atrain/tui.toml`), never committed.

---

## 12. Privacy and redaction

Default-on, applied before storage.

- Built-in patterns:
  - Provider keys (`sk-...`, `sk-or-v1-...`, Anthropic/OpenAI/OpenRouter formats).
  - GitHub tokens (`ghp_`, `gho_`, `github_pat_`), GitLab tokens.
  - AWS access keys and secret assignments.
  - Authorization/Bearer/Cookie header values.
  - `*_API_KEY=`, `*_TOKEN=`, `*_SECRET=`, private key blocks.
  - `.env`-style lines in tool output.
- Replacement is stable and typed: `«redacted:openai_key»`, so queries can count
  redactions without exposing values.
- Never read `auth.json`, opencode `account`/`credential`/`account_state`/
  `control_account`, or any credential store. Adapters use an explicit table/field
  allowlist, not a denylist.
- `atrain scan --no-redact` requires an explicit flag and prints a warning.
- `atrain doctor` reports how many redactions occurred per scan; redaction counts are
  stored in `ingest_runs`.
- Home paths are preserved by default for fidelity; `store_home_paths = false` rewrites
  `/home/<user>` and `/Users/<user>` to `~` and records that it did so.
- Docs must state clearly that tool output can contain third-party data and that
  publishing the archive publishes that data.

---

## 13. Performance targets

| Operation | Target |
|---|---|
| First full scan of current corpus (~0.8 GB JSONL + 1.3 GB opencode DB) | < 3 min on a laptop, bounded memory (< 500 MB RSS) |
| Seal one 64 MB compressed shard (zstd 9, framing, verify) | < 5 s |
| Seal current corpus (~8 shards) | < 60 s |
| Local query materialization of current corpus from shards | < 2 min |
| Incremental scan with no changes | < 1 s |
| Incremental scan with one new session | < 500 ms |
| Incremental save of a typical day | < 2 s, upload only new bytes |
| Session list render / filter 10k sessions | < 100 ms |
| FTS query over 10M rows | < 300 ms typical |
| Session detail open | < 100 ms |
| Direct `show` from a shard (no query DB) | < 2 s for a 64 MB shard |
| `atrain status --json` | < 200 ms |

Compression targets:

- Text/JSON records: **at least 4x** at zstd 9 (measured 4.8–8.8x on whole streams).
- Whole current archive: **under 500 MB** with images, under 250 MB without.
- Every committed shard/media pack: **under 256 MB**, target 64 MB.
- A save with no new records and no triggered seal must produce zero LFS objects.

Implementation techniques: streaming parsers, canonical record writers, one zstd stream
per shard, zstd 9 at seal time (once), versioned dictionaries, `part_chunk` framing for
large text, bulk materialization into SQLite, indexes on all filter/sort columns,
virtualized TUI lists, and parallel parsing with a single sealer.

---

## 14. Testing and quality

- **Unit tests** per adapter with tiny fixture files covering every event/part type,
  unknown types, malformed lines, truncated final lines, and alternate timestamps.
- **Canonicalization tests**: JSONL key order/whitespace/Unicode/number formatting;
  CBOR deterministic encoding; decimal cost representation; same logical records under
  JSONL and CBOR produce the same logical hash after normalization.
- **Golden snapshot tests** (`insta`) of canonical `SessionRecord`/archive records for
  each fixture.
- **Round-trip tests**: shard → materialize → `export --canonical` → re-seal a shard →
  identical logical records and session hashes.
- **Idempotency tests**: scan twice; staged session hash unchanged; seal twice with the
  same staging is a no-op; applying the same shard to the query DB twice is a no-op.
- **Incremental tests**: append a line; only the changed session fragment is replaced;
  rewrite/truncate the file; full reparse converges.
- **Shard accumulation tests**: many small sessions batch into one shard; a boundary
  starts a new shard; no session is split; an oversized session gets a dedicated shard;
  size and explicit/manual triggers fire correctly.
- **Shard format tests**: header/footer presence, record counts, logical hash excludes
  footer, file hash matches compressed bytes, truncated/partial shard is rejected,
  record order is deterministic.
- **Large-payload tests**: a 79 MB payload splits into ordered `part_chunk` records and
  reassembles exactly; `max_record_bytes` boundaries are enforced.
- **Media tests**: pack round-trip, duplicate blob dedup, index offsets/lengths,
  media-none policy, missing pack handling.
- **Compression tests**: fixture corpus ratio thresholds; dictionary version mismatch
  fails cleanly; base64 images are decoded; incompressible media is stored raw.
- **Materialization tests**: delete `<repo_root>/.atrain/query.db`, replay all shards, and get
  identical query/search results; catalog and query DB agree.
- **No-SQLite-archive test**: assert the committed archive contains no `.db`, `.db-wal`,
  or `.db-shm` files.
- **Repo-local state tests**: run from a nested cwd and with `--repo`; assert every
  staging/query/cache/lock/log path is under `<repo_root>/.atrain`, that no `~/.atrain`
  or `~/.config/atrain` is created, and that `.atrain/` is gitignored.
- **Size preflight tests**: simulated shard/media pack above the hard cap and above the
  absolute cap are refused; no index line is appended on failure.
- **opencode tests**: synthetic DBs for legacy-only, v2-only, both, and locked/WAL
  states (including reading a copy).
- **Redaction tests**: a secret-laden fixture must never contain the secret in any
  archive record, query table, FTS index, log, or JSON output.
- **Merge tests**: two repos with disjoint shards merge catalog lines; overlapping
  sessions are detected by `session_hash` and resolved deterministically.
- **CLI tests** (`assert_cmd`): JSON envelope, exit codes, `--dry-run` makes no writes.
- **TUI tests**: `ratatui::backend::TestBackend` + `insta` snapshots for each view;
  keybinding coverage.
- **Fuzz/property tests**: JSONL parser, canonical serializer, and ID derivation.
- **CI**: Linux/macOS/Windows, `cargo fmt --check`, `cargo clippy -D warnings`,
  `cargo test`, docs build. Checkout with `lfs: false` for code builds.
- **Benchmarks**: `criterion` for parser, canonical serialization, compression, seal, and
  materialization throughput; a scripted synthetic corpus for scale tests.

---

## 15. Execution phases

The detailed task breakdown lives in `doc/execution-plan.md`. This is the phase-level
summary used to order work and decide when a phase is complete.

| Phase | Focus | Depends on | Gate |
|---|---|---|---|
| **P0** | Decisions + repository bootstrap | — | Decisions recorded; empty workspace builds; CI green |
| **P1** | Archive + query skeleton | P0 | Synthetic multi-session shard works end to end |
| **P2** | pi/PiG ingest + first usable archive | P1 | Full pi+PiG corpus sealed and queryable; second scan no-op |
| **P3** | opencode + media + oversized payloads | P1, P2 | Legacy/v2 reconcile; 79 MB payload and media round-trip |
| **P4** | Query/search/export features | P1 | Search, export, stats, tags, diff work from CLI |
| **P5** | TUI | P2, P4 | Scan/seal/save/browse from TUI; 10k sessions responsive |
| **P6** | Git automation (single writer) | P2, P3 | Cron save/sync/check; recovery merge available |
| **P7** | Hardening + release | P2, P6 | Performance targets met; 3-OS CI; release artifact |

Critical path: `P0 → P1 → P2 → P6 → P7`. The query track (`P1 → P4 → P5`) and the
source track (`P1 → P2 → P3`) run in parallel after the Phase 1 skeleton.

Phase 1 is deliberately strict: prove canonical records, accumulated shards, catalogs,
and the archive/query separation with synthetic data before parsing real agent stores.
Every task in `doc/execution-plan.md` has an ID, dependencies, and a concrete "done when"
condition.

---

## 16. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| LFS quota growth | Can't push, archive unusable | Append-only shards, staging + accumulation, upload only sealed data, per-save byte report, media separation |
| A shard exceeds GitHub's 2 GB limit | Push fails / unusable archive | 256 MiB uncompressed accumulation, 64 MiB compressed target, 256 MiB hard cap, 512 MiB absolute refusal, preflight check |
| Too many tiny shards | Git/LFS object overhead, slow clone | Accumulate until the size trigger; no per-session shards; optional one-time repack with explicit cost |
| Canonicalization drift | Hashes differ, dedupe/verification fails | RFC 8785 JSON / RFC 8949 CBOR rules, decimal costs, golden hash fixtures, cross-codec tests |
| A single huge record blows memory | Seal/materialize OOM | `max_record_bytes` + ordered `part_chunk` records; streaming codec; bounded buffers |
| Shard corruption or truncation | Lost or unreadable history | zstd frame checksums, header/footer counts, logical+file hashes, verify before index append; sealed shards immutable |
| No direct SQL on shards | Slower ad-hoc inspection | Keep SQLite as the query layer; `show` fallback streams one shard; `query rebuild` is the recovery path |
| Query DB stale or corrupt | Wrong browse results | Track applied shard IDs/hashes in `query_meta`; `atrain query rebuild`; status warns on drift |
| Images dominate the archive (227 MB) | Budget pressure | Decode base64, separate media packs, `store_images=none` option, optional lossless optimization |
| Media pack missing/corrupt | Broken images in detail view | Media index + hash verification; show placeholder; `media verify`; packs are optional |
| Local query DB is large | Disk pressure | Configurable cache/query location, `cache prune`, direct shard reads for `show`, rebuild on demand |
| Compression CPU cost | Slow seals | zstd 9 only once per shard; level 3 quick mode; parallel record preparation |
| Dictionary version mismatch | Unreadable shards | Commit the dictionary, record version/hash in every shard header, refuse cleanly with a repair hint |
| Archive format evolution | Old shards unreadable | Versioned header, reader supports current+n-1, explicit `atrain migrate`/repack for older formats |
| opencode schema changes again | Adapter breaks silently | Version/table detection, contract tests, quarantine unknown versions, never fail the whole scan for one session |
| opencode DB locked or WAL-only data | Missing recent messages | Busy timeout + backup API/copy fallback; overlap cursor window; `--full` reconcile |
| Catalog JSONL conflict | Messy merge | Plain-text lines, `atrain index merge`, dedupe by shard hash/session ID, deterministic sort |
| Secrets in tool output | Leak on publish | Default redaction, allowlisted source fields, audit tests, docs warnings |
| Timestamp ambiguity | Wrong ordering/stats | Normalize to UTC ms, preserve raw, per-adapter tests |
| Partial/truncated writes | Duplicate or missing history | Index/catalog append only after a fully verified shard; source cursor advances only after staging fragment; idempotent scan |
| Local state written outside the repo | User-level clutter, wrong archive state | Resolve repo root first; all `.atrain` paths are repo-relative; reject absolute/user-level local paths; `doctor` checks placement; tests assert no `~/.atrain`. |
| Concurrent scans/seals | Corrupt staging or catalogs | `<repo_root>/.atrain/locks` + SQLite `BEGIN IMMEDIATE` for local state; one writer; clear error message |
| Source deletion | Archive loses history | Archival default; `missing_at` in query/catalog instead of deleting shards |
| Scope creep into semantic search | Delayed core value | Explicit non-goal; keep canonical records/FTS hooks for a future feature |

---

## 17. Resolved decisions (v1)

These decisions are locked for v1. They are reflected in the manifest defaults, the
archive model, and `doc/execution-plan.md`.

| # | Decision |
|---|---|
| 1 | **Single repository/folder.** Tool source and archive data live in one `atrain` repo; no split data repo for v1. |
| 2 | **JSONL** is the default record codec. CBOR remains an optional future codec, not v1 work. |
| 3 | **Thresholds:** 256 MiB uncompressed accumulation, 64 MiB compressed soft target, 256 MiB hard cap, 512 MiB absolute refusal. |
| 4 | **Seal policy: size-only.** `atrain seal` / `atrain save --seal` handles small archives; no background age trigger. |
| 5 | **Media:** separate binary media packs, not inline/base64. |
| 6 | **Compression:** zstd level 9 with the 64 KiB dictionary at seal. Level 19 cold repack remains optional. |
| 7 | **Large payloads:** `max_record_bytes = 8 MiB`, `part_chunk_bytes = 4 MiB`. |
| 8 | **Media pack format:** length-prefixed blob pack plus `media.index.jsonl`. |
| 9 | **Query DB:** auto-materialize on first browse/query if missing or stale. |
| 10 | **Session catalog:** keep `atrain.sessions.jsonl` for fast `ls`/`show` without the query DB. |
| 11 | **Sources in v1:** pi, pi-in-go/PiG, and opencode only. |
| 12 | **Privacy:** redaction on by default; preserve home paths unless configured otherwise. |
| 13 | **Git sync:** single writer. Append-only shards remain merge-safe, but multi-machine operation is not a v1 goal. |
| 14 | **LFS hosting/quota: deferred.** Focus on local shard creation, verification, and catalog integrity first. Revisit hosting before publishing (Phase 6/7). |
| 15 | **v1 scope accepted:** timeline/search/stats/export, no embeddings. License is MIT placeholder; author metadata must be filled before publishing. |

### Still to fill before publishing

- Actual license and author metadata in `atrain.toml`.
- LFS hosting/quota choice (GitHub free/paid, separate object store, or separate repo).
- Final package/binary name and release targets.

---

## 18. First implementation step

Create the workspace and the smallest end-to-end archive/query slice:

`atrain init` → `atrain scan --source pi --limit-sessions 3` (stage three sessions) → inspect the
canonical staging records → `atrain seal --max-sessions 3` → verify the resulting
`.jsonl.zst` shard has a header, footer, logical hash, file hash, and all three sessions
with no split → `atrain query rebuild` → `atrain ls` / `atrain show <session>` /
`atrain search <term>`.

Then repeat with many small synthetic sessions to prove shard accumulation: they must
batch into one shard until the 256 MiB trigger or an explicit `seal`, not create one
shard per session.

This proves source → adapter → canonical records → staging → accumulated compressed
shard → catalogs → SQLite query projection → CLI, while keeping the archive free of
SQLite. It locks in the three decisions that are expensive to change later: canonical
record format, append-only accumulated shards, and the archive/query separation.
