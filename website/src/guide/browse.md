# Browsing and filtering

`atrain ls` lists sealed sessions from the query database. Filters compose in SQL, so
pagination and large archives stay cheap; nothing is loaded into memory just to sort or
page.

## Basic listing

```bash
atrain ls
```

```text
SESSION                                STARTED              SOURCE     MODEL               MSGS TITLE
814267d3-31d3-5e96-b9fd-14f4e193aa06   2026-10-27T14:04:12.000Z synthetic  synthetic-model        2 Synthetic session 1
5671a392-1dd4-5fc2-b731-d9bb25c1e929   2026-10-27T14:03:12.000Z synthetic  synthetic-model        2 Synthetic session 0
```

The default sort is `started_desc` (newest first). Default limit is 50.

## Filters

| Flag | Meaning |
|---|---|
| `--source <kind>` | `pi`, `pig`, `opencode`, `synthetic` |
| `--project <id>` | Exact project ID |
| `--model <id>` | Exact model ID |
| `--title <text>` | Case-insensitive substring match on the title |
| `--since <epoch-ms>` | Started at or after this timestamp |
| `--until <epoch-ms>` | Started at or before this timestamp |

Examples:

```bash
# Everything from pi
atrain ls --source pi

# One model, newest first
atrain ls --model claude-sonnet-4 --limit 20

# A time window (epoch milliseconds)
atrain ls --since 1761984000000 --until 1762070400000

# Title search
atrain ls --title "parser" --sort title_asc
```

Timestamps are **epoch milliseconds**. To convert from a shell:

```bash
date -d '2026-11-01T00:00:00Z' +%s%3N
# macOS:
# date -j -f '%Y-%m-%dT%H:%M:%SZ' '2026-11-01T00:00:00Z' +%s000
```

## Sorting and pagination

```bash
atrain ls --sort started_desc   # default
atrain ls --sort started_asc    # oldest first
atrain ls --sort title_asc      # title A→Z
```

Aliases `newest` and `title` are accepted. Paginate with `--limit` and `--offset`:

```bash
atrain ls --limit 20 --offset 0
atrain ls --limit 20 --offset 20
```

## Machine-readable output

Every command supports `--json`, which emits a stable envelope on stdout:

```bash
atrain ls --source pi --json
```

```json
{
  "ok": true,
  "command": "ls",
  "data": {
    "sessions": [
      {
        "session_id": "814267d3-...",
        "started_at": 1793109852000,
        "source_kind": "synthetic",
        "model_id": "synthetic-model",
        "title": "Synthetic session 1",
        "message_count": 2
      }
    ],
    "shown": 1
  },
  "warnings": [],
  "errors": []
}
```

See [JSON output and exit codes](../reference/json-exit-codes.md) for the full contract.

## Archive statistics

```bash
atrain stats
```

Human output is pretty-printed JSON. When the query database exists, it includes
rollups by day, source, project, model, and tool usage, plus token and cost totals.
Without a query database it still reports shard/session/record counts and storage:

```json
{
  "shards": 1,
  "sessions": 2,
  "records": 14,
  "uncompressed_bytes": 3852,
  "compressed_bytes": 1068,
  "compression_ratio": 0.277,
  "media_bytes": 0,
  "projected_lfs_bytes": 0,
  "rollups": { "...": "..." }
}
```

`projected_lfs_bytes` estimates what the currently staged data would add after
compression.

## Health and status

```bash
atrain status
```

Reports the repository path, staging bytes/records/sessions, shard and catalog counts,
query-db row counts, the seal trigger, and warnings. Use it after a scan or before a
save.

```bash
atrain doctor        # checks local state, manifest/catalog drift, shard integrity
atrain doctor --fix  # applies safe repairs (creates missing local state)
atrain verify        # re-hashes every indexed shard against the catalogs
```

Next: [Searching](search.md).
