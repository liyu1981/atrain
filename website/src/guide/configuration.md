# Configuration

The archive is configured by a single committed file, `atrain.toml`. `atrain init`
creates it from a working template. The loader rejects unknown fields, so a typo
produces a clear config error instead of being silently ignored.

> Local state paths (`[query].query_db`, `staging_dir`, `cache_dir`) must stay under
> `.atrain/`. Absolute paths and paths outside `.atrain/` are rejected.

## Minimal manifest

Only `manifest_version` is strictly required; every other section has defaults.

```toml
manifest_version = 1
```

A fresh `atrain init` writes the full template with all defaults spelled out.

## `[project]` and `[author]`

Metadata for humans and publishing. Fill these in before sharing the archive.

```toml
[project]
name = "atrain"
description = "Agent Trajectory Index"
repository = "https://github.com/liyu1981/atrain"
license = "MIT"

[author]
name = "Your Name"
email = "you@example.com"
github = "your-handle"
```

## `[archive]`

Where shards, media, and catalogs live, and how records are encoded.

```toml
[archive]
shard_dir = "shards"
media_dir = "media"
index_file = "atrain.index.jsonl"
sessions_file = "atrain.sessions.jsonl"
annotations_file = "annotations.jsonl"
record_codec = "jsonl"    # "jsonl" | "cbor"
compression = "zstd"
zstd_level = 9
zstd_long = 27
# dictionary = "dict/atrain-v1.zdict"
```

`jsonl` is the v1 codec. `cbor` is modeled but not implemented for v1. The dictionary
is optional; v1 does not use one.

## `[seal]`

When and how staged data becomes shards.

```toml
[seal]
shard_target_uncompressed_bytes = 268435456  # 256 MiB accumulation trigger
shard_target_compressed_bytes = 67108864     # 64 MiB soft LFS target
shard_hard_max_bytes = 268435456             # 256 MiB hard cap
commit_absolute_max_bytes = 536870912        # 512 MiB; refuse above this
seal_policy = "size"                         # "size" | "manual"
max_record_bytes = 8388608                   # split larger text into part_chunk
payload_chunk_bytes = 4194304
```

Sessions are never split across shards. A session larger than the trigger gets its own
shard and is reported as oversized. The hard cap and absolute refusal are safety rails
for Git hosting.

## `[media]`

Binary blobs are stored in separate zstd packs, never inline.

```toml
[media]
store_images = "separate"   # "separate" | "none"
pack_target_bytes = 67108864
pack_hard_max_bytes = 268435456
```

`none` skips image storage. Duplicate blobs are stored once by content hash.

## `[query]`

Local-only, disposable paths.

```toml
[query]
query_db = ".atrain/query.db"
staging_dir = ".atrain/staging"
cache_dir = ".atrain/cache"
fts = "local"
```

These paths are relative to the repository root and must stay under `.atrain/`. The
query database is rebuildable; deleting it loses no archive data.

## `[sources]`

Where sessions come from.

```toml
[sources.pi]
enabled = true
root = "~/.pi/agent/sessions"

[sources.pig]
enabled = true
root = "~/.pig/agent/sessions"

[sources.opencode]
enabled = true
db = "~/.local/share/opencode/opencode.db"
snapshot = "auto"   # "auto" | "backup-api" | "copy"
```

`~` is expanded. If `root` is omitted, the default location for that source is used.
See [Scanning real sessions](ingest.md) for the current pipeline status.

## `[privacy]`

```toml
[privacy]
redact = true
extra_patterns = []
store_home_paths = true
```

- `redact` — policy flag for typed secret redaction. The current CLI scan pipeline
  always redacts, regardless of this value; keep it `true` to record the intent.
- `extra_patterns` — reserved for additional regexes. The current Kingfisher-based
  scanner does not apply them yet.
- `store_home_paths` — when `false`, the core offers home-path rewriting; the CLI scan
  pipeline currently preserves paths.

## `[git]`

```toml
[git]
lfs = true
auto_push = false
commit_prefix = "atrain: "
```

- `lfs` — expect Git LFS for shards and media packs.
- `auto_push` — reserved for automatic push behavior; the explicit commands are
  `atrain git save --push` and `atrain git sync`.
- `commit_prefix` — the documented commit message prefix (the built-in save message
  currently uses `atrain: `).

## Environment and flags

| Variable / flag | Effect |
|---|---|
| `--repo <path>` | Operate on another archive instead of the current Git worktree |
| `--json` | Stable JSON envelope on stdout |
| `--quiet` | Suppress non-error human output |
| `NO_COLOR` | Disable TUI/CLI styling |
| `GIT_LFS_SKIP_SMUDGE=1` | Clone without downloading LFS shard contents |

Next: [CLI reference](../reference/cli.md).
