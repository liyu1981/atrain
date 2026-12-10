# atrain — Agent Trajectory Index

A durable, queryable archive of local agent session histories (pi, pi-in-go/PiG,
opencode). Sessions are normalized into canonical records, sealed into immutable
zstd-compressed shards committed to Git + Git LFS, and projected into a disposable
local SQLite query DB for browsing and search.

**Status: early development (Phase 0/1).** The design is settled; see the docs
below before contributing.

## Documentation

- [`doc/plan.md`](doc/plan.md) — architecture, data model, storage decisions.
- [`doc/execution-plan.md`](doc/execution-plan.md) — phases, tasks, gates.
- [`doc/decisions.md`](doc/decisions.md) — locked v1 decisions and deferred items.
- [`doc/research-notes.md`](doc/research-notes.md) — observed source formats and measurements.

## Repository layout

```
crates/atrain-core/   # archive, staging, query, adapters, ingest, redaction, git
crates/atrain-cli/    # `atrain` binary
crates/atrain-tui/    # ratatui application
atrain.toml           # committed archive manifest (template)
fixtures/             # anonymized/synthetic test inputs
.atrain/              # local-only state (gitignored): staging, query DB, locks, logs
```

## Usage (Phase 1)

```sh
atrain init                 # create atrain.toml, catalogs, and .atrain/ local state
atrain stage-synthetics -n 3 # stage deterministic synthetic sessions (dev aid)
atrain seal                 # seal staged sessions into shards/ + catalogs
atrain verify               # re-hash every indexed shard against the catalogs
atrain query rebuild        # rebuild the disposable .atrain/query.db from shards
atrain ls                   # list sealed sessions (newest first)
atrain show <session-id>    # render one session timeline from its shard
atrain status               # staging/seal/query-db health
atrain doctor --fix         # check and repair repo-local state
```

Every command accepts `--json` for a stable `{ok, command, data, warnings,
errors}` envelope on stdout and `--repo <path>` to target another archive.
Exit codes: 0 success, 1 runtime/IO, 2 usage/config, 3 integrity, 4 git/LFS,
5 seal aborted.

Real session ingest (pi/PiG/opencode adapters) lands in Phase 2; until then
`stage-synthetics` is the only way to put data into staging.

## Building

```sh
cargo build
cargo test
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

If this repository grows archive data tracked by Git LFS, clone with LFS smudge
disabled for code-only builds:

```sh
GIT_LFS_SKIP_SMUDGE=1 git clone <url>
```

## License

MIT — see [LICENSE](LICENSE). Author metadata placeholders in `atrain.toml`
must be filled before publishing.
## Phase 2: pi/PiG ingest

Phase 2 adds real ingest from pi and PiG session directories.

### Ingest

```bash
# Scan pi/PiG sessions and stage them
atrain ingest

# Or limit to N files for testing
atrain ingest --max-files 10
```

The ingest pipeline:
1. Discovers session files under the configured source root
2. Uses incremental cursors to skip unchanged files
3. Parses pi/PiG v3 JSONL format (messages, parts, tool calls, usage/cost)
4. Stages fragments atomically

### Redaction

Secrets are redacted by default before storage. Built-in patterns cover:
- OpenAI/Anthropic keys (`sk-...`, `sk-or-v1-...`)
- GitHub tokens (`ghp_`, `gho_`, `github_pat_`)
- GitLab tokens (`glpat-`)
- AWS access keys (`AKIA...`)
- Bearer tokens
- `*_API_KEY=`, `*_TOKEN=`, `*_SECRET=` assignments
- Private key blocks

Replacement is stable and typed: `«redacted:openai_key»`.

To disable redaction (not recommended):
```bash
atrain ingest --no-redact
```

### Statistics

```bash
atrain stats
```

Reports shard count, session count, record count, and storage usage.

## Phase 3: opencode + media + oversized payloads

Phase 3 adds opencode ingest alongside pi/PiG.

### opencode sources

atrain reads opencode's SQLite database through a consistent snapshot
(rusqlite backup API, with a raw-copy fallback including `-wal`/`-shm`
sidecars). The source DB is opened read-only and never written to, so a
live, locked opencode instance is safe to scan.

Both schema families are supported and auto-detected:

- **Legacy**: `session` / `message` / `part`
- **v2**: `session_v2` / `session_message` / `session_part`

When both families exist (migration-era databases), rows reconcile by
session/message id — v2 wins on conflict — so every session materializes
exactly once with no duplicated messages or parts. Tool parts derive
`tool_call` + `tool_result` records with the original call id preserved.
Only allowlisted tables are read: `account`, `credential`, and any other
auth tables are never touched.

### Oversized payloads

Part text larger than `[seal].payload_chunk_bytes` (default 4 MiB) is
split into `part_chunk` records at UTF-8-safe boundaries and reassembled
byte-exactly. Verified end-to-end with 79 MB payloads (the size observed
in real opencode `summary.diffs` rows).

### Media packs

Binary blobs (images and attachments) never live in record streams. They
are written to zstd-compressed packs under `media/` (Git LFS tracked) with
a plain-JSONL index mapping `blake3(content)` to pack, offset, and length.
Duplicate blobs are stored once. `[media].store_images` accepts `separate`
(default) or `none`. Missing or corrupt packs are reported as integrity
errors.

### Redaction audit

Redaction (on by default) covers opencode tool output and structured
metadata: every string inside tool arguments, results, and message text is
scanned with the typed `«redacted:kind»` patterns before storage.
