# Archive format

The committed archive is plain files in a Git repository. Shards hold the records;
small text catalogs index them.

## Repository layout

```text
atrain.toml                    # manifest (committed)
atrain.index.jsonl             # shard catalog (committed)
atrain.sessions.jsonl          # session -> shard catalog (committed)
annotations.jsonl              # tags/notes (committed)
media.index.jsonl              # media blob -> pack index (committed)
shards/YYYY/MM/<shard>.jsonl.zst   # records (Git LFS)
media/YYYY/MM/<pack>.pack.zst      # binary media (Git LFS)
.atrain/                       # local state, never committed
├── staging/
├── query.db
├── cache/
├── locks/
├── logs/
└── instance.toml
```

## Shards

A shard is one zstd-compressed canonical JSONL stream:

```text
shard_header
<session records in (started_at, id) order>
shard_footer
```

- **Header** — `v`, `shard_id`, `record_codec`, `compression`, optional
  `dict_version`, `tool_version`, `created_at` (epoch ms), `source_kinds`, metadata.
- **Body** — session records and their messages, parts, events, media refs, and chunks.
  Sessions are ordered by `(started_at, id)`; a session's child records follow it.
- **Footer** — `record_count`, `session_count`, `logical_sha256`, `created_at`.

`logical_sha256` is blake3 over the uncompressed canonical bytes of header + body,
excluding the footer. `file_sha256` (in the index) is over the compressed file. This
separation means repacking at a different zstd level changes the file hash but not the
logical identity.

A session is never split across shards. If a single session exceeds the seal trigger,
it gets a dedicated shard and is reported as oversized. Every committed shard stays
under the hard cap (default 256 MiB; target 64 MiB compressed).

## Canonical records

Records are JSON objects with a `type` tag:

```json
{"type":"session","v":1,"id":"...","source_kind":"pi",...}
{"type":"message","v":1,"id":"...","session_id":"...","seq":0,"role":"user",...}
{"type":"part","v":1,"id":"...","message_id":"...","session_id":"...","seq":0,"kind":"text","text":"...",...}
```

Canonicalization means:

- keys are sorted;
- cost is a decimal string, not a float;
- timestamps are epoch milliseconds;
- unknown/future fields are preserved in an `extra` map and survive round trips;
- IDs are deterministic from source identity and record identity.

Record types: `session`, `session_event`, `message`, `part`, `part_chunk`,
`media_ref`, plus `shard_header` and `shard_footer`.

### Oversized parts

Text larger than `[seal].payload_chunk_bytes` (default 4 MiB) is split into
`part_chunk` records at UTF-8-safe boundaries. Readers reassemble the bytes exactly;
the chunking is an internal storage detail.

## Catalogs

### `atrain.index.jsonl`

One line per shard:

```json
{
  "shard_id": "2026-12-10T20-29-13Z-0a1614c9-0001",
  "path": "shards/2026/12/2026-12-10T20-29-13Z-0a1614c9-0001.jsonl.zst",
  "record_codec": "jsonl",
  "compression": "zstd",
  "tool_version": "0.0.0",
  "created_at": 1793109792000,
  "source_kinds": ["pi"],
  "logical_sha256": "...",
  "file_sha256": "...",
  "bytes": 1068,
  "uncompressed_bytes": 3852,
  "record_count": 14,
  "session_count": 2,
  "session_first_started_at": 1793109792000,
  "session_last_started_at": 1793109852000
}
```

### `atrain.sessions.jsonl`

One line per session:

```json
{
  "session_id": "...",
  "shard": "shards/2026/12/....jsonl.zst",
  "shard_id": "...",
  "source_kind": "pi",
  "project_id": "...",
  "title": "...",
  "started_at": 1793109792000,
  "ended_at": 1793109822000,
  "model_provider": "anthropic",
  "model_id": "...",
  "record_count": 7,
  "message_count": 2,
  "session_hash": "..."
}
```

This catalog lets `ls`/`show` work without the query database and makes session
lookup cheap.

### Annotations

`annotations.jsonl` is append-only. Adding a tag or note never rewrites a shard.

### Media index

`media.index.jsonl` maps `blake3(content)` to a pack path, offset, and length. Binary
blobs are stored once and never base64-inlined into records.

## Media packs

Media packs are length-prefixed, zstd-compressed binary files. The index is plain JSONL
so it merges cleanly. Missing or corrupt packs are reported as integrity errors.

## Query database

`.atrain/query.db` is SQLite (WAL) with `sessions`, `messages`, `parts`,
`session_events`, and an FTS5 table over part text and tool names. It is derived:

```bash
rm -f .atrain/query.db*
atrain query rebuild
```

The rebuild is deterministic from the shards. The database is never committed and may
be deleted at any time.

## Integrity model

| Check | What it catches |
|---|---|
| `atrain verify` | Shard bytes vs. `file_sha256`, header/footer, logical hash |
| `atrain doctor` | Missing catalogs, local state drift, manifest issues |
| `atrain status` | Staging/seal/query-db health and warnings |
| `atrain git check` | LFS tracking, shard caps, lock, `.gitignore` |

If a shard fails verification, `atrain repair` removes that shard and its catalog lines
and rebuilds the query database. Data in the bad shard is lost unless you have a
backup; good shards are never rewritten.

Next: [Privacy and redaction](privacy.md).
