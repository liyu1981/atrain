# atrain — Agentic Trajectory Information

A durable, queryable archive of local agent session histories (pi, pi-in-go/PiG,
opencode). Sessions are normalized into canonical records, sealed into immutable
zstd-compressed shards committed to Git + Git LFS, and projected into a disposable
local SQLite query DB for browsing and search.

**Status: early development (Phase 0/1).** The design is settled; see the docs
below before contributing.

## Install

Run it without installing (the npm wrapper downloads the release binary for
your platform on install):

```
npx @liyu1981/atrain --version
```

One-line install of the latest release binary.

Linux/macOS:

```
curl -fsSL https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.sh | bash
```

Windows (PowerShell):

```
irm https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.ps1 | iex
```

Or build from source:

```
cargo install --git https://github.com/liyu1981/atrain atrain-cli
```

## Documentation

- [Documentation site](https://liyu1981.github.io/atrain/) — user guide, CLI reference,
  and walkthroughs (static HTML in [`website/`](website/); published to GitHub Pages
  on every push).
- [`doc/plan.md`](doc/plan.md) — architecture, data model, storage decisions.
- [`doc/execution-plan.md`](doc/execution-plan.md) — phases, tasks, gates.
- [`doc/decisions.md`](doc/decisions.md) — locked v1 decisions and deferred items.
- [`doc/research-notes.md`](doc/research-notes.md) — observed source formats and measurements.

## Repository layout

```
crates/atrain-core/   # archive, staging, query, adapters, ingest, redaction, git
crates/atrain-cli/    # `atrain` binary (CLI + TUI in one binary)
atrain.toml           # committed archive manifest (template)
atrain/               # archive data: shards/, catalogs, media (created by `atrain init`)
fixtures/             # anonymized/synthetic test inputs
.atrain/              # local-only state (gitignored): staging, query DB, locks, logs
```

## Usage (Phase 1)

```sh
atrain init                 # create atrain.toml, catalogs, and .atrain/ local state
atrain stage-synthetics -n 3 # stage deterministic synthetic sessions (dev aid)
atrain seal                 # seal staged sessions into atrain/shards/ + catalogs
atrain archive verify               # re-hash every indexed shard against the catalogs
atrain cache rebuild        # rebuild the disposable .atrain/query.db from shards
atrain archive ls                   # list sealed sessions (newest first)
atrain archive show <session-id>    # render one session timeline from its shard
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
atrain archive stats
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
are written to zstd-compressed packs under `atrain/media/` (Git LFS tracked) with
a plain-JSONL index mapping `blake3(content)` to pack, offset, and length.
Duplicate blobs are stored once. `[media].store_images` accepts `separate`
(default) or `none`. Missing or corrupt packs are reported as integrity
errors.

### Redaction audit

Redaction (on by default) covers opencode tool output and structured
metadata: every string inside tool arguments, results, and message text is
scanned with the typed `«redacted:kind»` patterns before storage.

## Phase 4: query, search, and export

Phase 4 makes the archive useful for investigation, independent of source work.

### Search

`atrain archive search` runs FTS5 full-text search over indexed part text and tool
names, ranked by BM25 with snippet context:

```bash
atrain archive search "parse error"
atrain archive search bash --kind tool_call --source pi --limit 50
atrain archive search "*" --source opencode --offset 20   # "*" matches everything
```

The query DB (`.atrain/query.db`) is derived and disposable; it is
auto-materialized when missing and always rebuildable from shards with
identical results.

### List with filters

`atrain archive ls` composes filters in SQL (nothing is loaded into memory):

```bash
atrain archive ls --source pi --model model-a --since 1761984000000
atrain archive ls --title "parser" --sort title_asc --limit 20 --offset 40
```

### Stats rollups

`atrain archive stats` adds day/source/project/model rollups (sessions, messages,
tokens, cost) and tool-usage counts when the query DB is materialized:

```bash
atrain archive stats --json
```

### Export

```bash
atrain archive export <session-prefix>                     # markdown timeline
atrain archive export <session-prefix> --format jsonl      # canonical records
atrain archive export <session-prefix> --canonical         # re-importable stream
atrain archive export --source pi --max-sessions 100 --out exports/pi.jsonl
```

Canonical exports re-import to identical logical records (verified by
session hash).

### Tags and annotations

```bash
atrain archive annotate <session> --tag interesting
atrain archive annotate <session> --note "reviewed 2026-11-01"
atrain archive annotations --kind tag
```

Annotations live in `atrain/annotations.jsonl` (plain Git, never shards), are
materialized into the query DB, and survive query rebuilds — no shard
rewrite is ever needed.

### Session diff

```bash
atrain archive diff <session-a> <session-b>
```

Structural comparison of turn/tool sequences: aligned turns show `same` or
`changed` (with text similarity), unaligned turns show `only-A`/`only-B`.

## Phase 5: TUI

`atrain tui` is a ratatui browser and control surface on top of the core.
It never depends on the CLI, never pushes to Git automatically, and reads
only the query layer — every archive write goes through `atrain-core`
service functions behind an explicit `y/N` confirmation.

```bash
atrain tui --repo /path/to/archive
atrain tui --print-keys   # document the keymap, no TTY needed
```

Views (keys in parentheses; `?` opens the in-app help overlay):

- **Dashboard** (`d`) — staging/query sizes, counts, seal trigger state,
  health warnings. Numbers are the same `status::snapshot` the CLI prints.
- **Sessions** (`s`) — SQL-composed filters, client-side fuzzy filter (`/`),
  sort cycling (`o`), source cycling (`c`), pagination (`n`/`p`). A 10k
  session list pages in well under the target.
- **Session detail** (`Enter` from the list) — virtualized timeline: one
  page of messages at a time, parts loaded lazily per message, collapsible
  (`space`), and a canonical inspector (`c`) for the selected message.
- **Search** (`f`) — FTS5 query with snippets; `Enter` on a hit jumps to
  the exact message row in the detail view.
- **Scan / Seal / Save** (`a`) — staged/sealed byte counts and the three
  mutating operations, each confirm-gated. Save commits locally; the TUI
  never pushes.
- **Stats & budget** (`t`) — rollups by source/model/tool, compression
  ratio, and projected LFS growth if staging were sealed now. Same
  `stats::snapshot` as `atrain archive stats --json`.
- **Maintenance** (`m`) — doctor checks, shard verify, query rebuild, cache
  prune, media/LFS state. Every operation asks `y/N` and reports results.

`NO_COLOR` (or `--no-color`) suppresses styling. Exit is always clean: raw
mode off and the alternate screen left, even on errors.

## Phase 6: Git automation (single writer)

The archive is safe to run from cron for a single writer. Ingest stays
explicit (`atrain stage`, `atrain seal`); pull/push are plain git commands.
The one atrain git command is `commit`:

```bash
# Commit pending shards/catalogs/.gitattributes. LFS repo config is
# installed automatically; with -m the message is used, otherwise git
# opens the editor. No-op (nothing pending) produces no commit.
atrain commit -m "atrain: seal 2026-12"

# Preflight before mutating operations (LFS tracking, shard caps, lock).
atrain git check
```

The full archive loop composes the explicit steps:

```bash
atrain stage && atrain seal && atrain commit && git push
```

### Cron workflow

A CI/cron job (see `.github/workflows/ci.yml`, `cron-archive-loop`) simulates the
single-writer loop against a scratch repo with a `file://` remote (no
network):

1. `atrain init` — create manifest, catalogs, `.gitignore`, `.gitattributes`.
2. `atrain stage` (or `atrain stage-synthetics`) — stage sessions.
3. `atrain seal` — seal staged sessions into shards.
4. `atrain commit -m "…"` — commit shards + catalogs (LFS-aware).
5. `git push` — plain git push (LFS objects upload via the pre-push hook).

A second `atrain commit` with nothing pending is a no-op: no commit,
zero new LFS objects.

### LFS hosting (decided)

Git LFS in the same GitHub repo (single repository). Free tier: 1 GB storage
+ 1 GB bandwidth/month; paid packs $5 per 50 GB. Revisit if the archive
approaches ~10 GB or the bandwidth limit. LFS scope is limited to
`atrain/shards/**/*.jsonl.zst`, `atrain/shards/**/*.cbor.zst`, and
`atrain/media/**/*.pack.zst`; plain-text catalogs stay in plain Git.

## Archive format spec

### Shards
A shard is one zstd-compressed file under `atrain/shards/YYYY/MM/<shard-id>.jsonl.zst`,
tracked by Git LFS. Its canonical record stream (JSONL, sorted keys) is:

```
shard_header
<session records in (started_at, id) order>
shard_footer
```

- `shard_header`: `shard_id`, `record_codec` (`jsonl`), `compression` (`zstd`),
  `tool_version`, `created_at`, `source_kinds`. No dictionary in v1.
- `shard_footer`: `record_count`, `session_count`, `logical_sha256`
  (blake3 over header+body, excluding the footer), `created_at`.
- `logical_sha256` identifies the logical content; `file_sha256` (in the
  catalog index) identifies the compressed bytes. Repacking at a different
  zstd level changes `file_sha256` but not `logical_sha256`.

Sessions are never split across shards; a session larger than the seal
trigger gets a dedicated shard (reported as oversized). Every committed
shard is under the hard cap (256 MiB; target 64 MiB).

### Catalogs (plain Git, never LFS)
- `atrain/atrain.index.jsonl` — one line per shard: `shard_id`, `path`,
  `file_sha256`, `logical_sha256`, `bytes`, `uncompressed_bytes`, counts.
- `atrain/atrain.sessions.jsonl` — one line per session → shard mapping.
- `atrain/annotations.jsonl` — tags/notes, never shard-rewritten on rebuild.
- `atrain/media/media.index.jsonl` — `blake3(content)` → pack, offset, length.

### Query DB (disposable, derived)
`.atrain/query.db` (SQLite, WAL) is materialized from shards on
`atrain cache rebuild`. It holds `sessions`, `messages`, `parts`, and an
FTS5 `parts_fts` table. It can always be deleted and rebuilt with
identical results; v1 DBs are refused (run `atrain cache rebuild`).

## Recovery / runbook

All operations are idempotent and the archive is append-only; here is what
to do for each failure mode:

| Problem | Detection | Recovery |
|---------|-----------|----------|
| Truncated / corrupt shard | `atrain archive verify` fails with integrity error | `atrain archive repair` drops the bad shard + its catalog lines and rebuilds the query DB; data in that shard is lost unless you have a backup |
| Shard missing from disk | `atrain archive verify` / `atrain check` | Same as above (treat as corrupt) |
| Corrupt query DB | `atrain cache rebuild` fails to open `.atrain/query.db` | `rm .atrain/query.db*` then `atrain cache rebuild` (query DB is derived; nothing is lost) |
| Query DB stale vs index | `atrain status` / `atrain check` warns | `atrain cache rebuild` |
| Preflight fails (oversized shard, LFS not tracked) | `atrain git check` / `atrain commit` fails | Fix `.gitattributes` / remove the oversized object, then re-run |

`atrain archive repair` never rewrites a good shard and never touches media packs.
It reports exactly which shards and sessions were removed.

## Privacy notes

- Redaction is **on by default** for all adapters: message text, thinking,
  tool arguments, and tool output pass through typed redaction
  (`«redacted:kind»`) before storage. `with_redaction(false)` is an explicit
  audit escape hatch.
- Credential/account tables are never read from opencode (only allowlisted
  tables: sessions, messages, parts).
- Cost is stored as a decimal string, never a float (`CAST(... AS REAL)` only
  for display rollups).
- `.atrain/` (staging, query DB, locks, logs, cache) is gitignored and never
  committed; it never leaves the local machine.
- Media blobs live in separate zstd packs (never inline/base64 in records);
  duplicate blobs are stored once by `blake3(content)` hash.
- The TUI never pushes to Git; every mutating operation (seal/save/verify/
  rebuild/prune) requires explicit `y` confirmation.

## CLI reference

Every command accepts `--repo <path>`, `--json` (stable envelope on stdout),
and `--quiet`. Exit codes: 0 success, 1 runtime/IO, 2 usage/config,
3 integrity, 4 git/LFS, 5 seal aborted.

```
init [--git-lfs]              create manifest, catalogs, .gitignore, .gitattributes
stage [--author-hash HASH]    stage configured sources into staging
seal [--max-sessions N] [--dry-run]
                              seal staged sessions into shards + catalogs
commit [-m MSG]               commit pending shards/catalogs (LFS-aware;
                              no -m ⇒ git opens the editor)
status                        staging/seal/query-db health (JSON: status::snapshot)
doctor [--fix]                check and repair repo-local state (JSON: doctor::run)

cache cursors [--path SUBSTR] reset stage cursors for a full re-stage
cache rebuild                 rebuild .atrain/query.db from all shards

archive ls [--source|--project|--model|--since|--until|--title|--sort|--limit|--offset]
                              list sealed sessions (SQL filters, nothing in memory)
archive search <query> [--limit|--offset|--source|--session|--role|--kind]
                              FTS5 search over part text + tool names
archive show <session-id> [--format text|json]
                              render one session timeline
archive stats                 shard/session/record/storage + rollups (JSON: stats::snapshot)
archive export <session-prefix> [--format md|json|jsonl] [--canonical] [--out file]
                              export a session or filtered set
archive annotate <session> [--tag T|--note N]     append a tag/note (annotations.jsonl)
archive annotations [--session|--kind|--value]     list annotations
archive diff <a> <b>          structural turn/tool comparison of two sessions
archive verify                re-hash every indexed shard against the catalogs
archive repair                drop corrupt/missing shards, rebuild query DB

skill                         print the embedded agent skill (SKILL.md)
git check                     preflight: lock, git, LFS, shard caps, gitignore
git hook-install              pre-commit (blocks on failed check) + pre-push (warns)
git hook-uninstall            remove atrain-managed hooks (never user hooks)
```

TUI: `atrain tui --repo <path>` — `?` shows the full keymap.
