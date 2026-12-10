# Core concepts

atrain separates four things that are easy to conflate: **source history**,
**staging**, the **committed archive**, and the **query projection**. Each layer has a
different lifetime and a different safety story.

```text
agent session files / databases
        │  scan + parse + redact
        ▼
.atrain/staging/        local, disposable, never committed
        │  seal
        ▼
shards/*.zst + catalogs      immutable, committed with Git (+ LFS)
        │  project
        ▼
.atrain/query.db       local SQLite + FTS5, disposable, rebuildable
```

## Canonical records

Every source is normalized into the same record model:

| Record | Meaning |
|---|---|
| `session` | One agent conversation: source, project, cwd, model, timestamps, tokens, cost |
| `message` | A turn within a session: role, sequence, parent, timestamp |
| `part` | Content attached to a message: text, thinking, tool call, tool result, media reference |
| `session_event` | Source-level events that are not messages (model switches, errors, etc.) |
| `part_chunk` | A byte-exact chunk of an oversized part, reassembled on read |

IDs are deterministic. The same source session produces the same session ID, which is
what makes re-scans idempotent and makes `atrain show <prefix>` stable.

Records are serialized as canonical JSONL with sorted keys. Cost is stored as a decimal
string, never a float.

## Staging

Staging is the mutable workspace under `.atrain/staging/`. A scan parses a source file
and writes (or replaces) a session fragment there. Staging is:

- **incremental** — a per-file cursor records size, mtime, inode, a prefix hash, and
  the last complete line offset; unchanged files are skipped;
- **local** — nothing under `.atrain/` is ever committed;
- **disposable** — if staging is lost, the next scan can rebuild it from the source.

A partial final line never advances the cursor, so a half-written session file is
picked up on a later scan.

## Shards and catalogs

`atrain seal` packs whole staged sessions into immutable shards:

```text
shards/YYYY/MM/<shard-id>.jsonl.zst
```

Each shard is a zstd-compressed canonical record stream:

```text
shard_header
<session records in (started_at, id) order>
shard_footer
```

Sessions are never split across shards. A session larger than the seal trigger gets its
own shard and is reported as oversized. Shards are tracked by **Git LFS**; the small
text catalogs are plain Git and line-mergeable:

| File | Purpose |
|---|---|
| `atrain.index.jsonl` | One line per shard: path, file hash, logical hash, sizes, counts |
| `atrain.sessions.jsonl` | Session ID → shard mapping |
| `annotations.jsonl` | Tags and notes, appended without rewriting shards |
| `media.index.jsonl` | Content hash → media pack, offset, length |

The **logical hash** identifies the record content; the **file hash** identifies the
compressed bytes. Recompressing a shard at a different level changes the file hash but
not the logical hash.

## Query database

`.atrain/query.db` is a SQLite database materialized from the shards. It holds
`sessions`, `messages`, `parts`, `session_events`, and an FTS5 table over part text and
tool names.

It is a **projection**, not a source of truth:

```bash
rm -f .atrain/query.db*
atrain query rebuild
```

Rebuilding from the same shards produces the same logical results. `ls`, `search`,
`show`, and `stats` use the query database when they can; `show` can fall back to the
shard.

## Redaction

Redaction runs **before staging**. Message text, thinking, tool arguments, and tool
results are scanned for typed secret patterns and replaced with stable markers such as
`«redacted:openai-api-key»`. Credential/account tables are never read from source
databases.

## Single writer

The archive is designed for **one writer**. Cron or a single machine runs:

```bash
atrain git save
atrain git sync
```

`save` scans, seals, and commits; `sync` pulls with rebase and pushes. A run with no
new sessions produces no commit and no LFS upload. Do not run two writers against the
same remote concurrently.

Next: [Scanning real sessions](../guide/ingest.md).
