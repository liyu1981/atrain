# Scanning real sessions

Real histories enter the archive through a **scan**, which discovers source files,
parses them into canonical records, redacts secrets, and writes session fragments to
staging. Sealing and committing happen separately (or in one step with
`atrain git save`).

> **Current status:** the scan pipeline reads the **pi** source root configured under
> `[sources.pi]`. PiG uses the same JSONL session format and the core has adapters for
> it, but the CLI scan loop does not yet walk `[sources.pig]`. opencode support exists
> in core but is not yet wired into the CLI scan. This page documents the pipeline as
> it behaves today and marks the parts that are still landing.

## Configure the source

`atrain init` writes a complete `atrain.toml`. The source section looks like this:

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
snapshot = "auto" # "auto" | "backup-api" | "copy"
```

`~` is expanded. If `root` is omitted, atrain uses the default location for that
source. To archive from a non-standard directory, point `root` at it. Set
`enabled = false` to skip a source.

Check what atrain sees:

```bash
atrain status
atrain doctor
```

## Scan and save

The single-writer command scans, seals, and commits in one pass:

```bash
atrain git save
```

What happens:

1. Discover session files under the configured source root.
2. Compare each file with its cursor and skip unchanged files.
3. Parse changed files into canonical records.
4. Redact secrets from message text, thinking, tool arguments, and tool results.
5. Write session fragments to `.atrain/staging/`.
6. Seal staged sessions into shards.
7. Commit shards, catalogs, and `.gitattributes` locally.

A run with nothing new is a no-op: no seal, no commit, no LFS objects.

To scan without committing, use the TUI's **Scan** action (`a` → Scan) or drive the
core pipeline from your own code. The current CLI does not expose a standalone
`atrain ingest` subcommand.

> **Note:** `atrain git save` does not push. Run `atrain git sync` afterwards, or use
> `atrain git save --push` to commit and push in one step.

## Incremental behavior

Each source file gets a cursor with `(size, mtime_ns, inode, prefix_hash,
last_offset)`. On the next scan:

| Change | Action |
|---|---|
| No cursor, prefix hash changed, file shrank, or inode changed | Full reparse |
| Same prefix, size, and mtime | Skip |
| Same prefix, larger file | Append from the last complete line |

A file whose final line is incomplete is re-read on the next scan once the writer
finishes it. Fragments are replaced wholesale for the affected session, so re-scanning
is idempotent.

Cursors live under `.atrain/` and are only advanced after a fragment is written
successfully. If a scan crashes mid-run, at most the in-flight file is repeated.

## Redaction

Redaction is on by default. It covers common credential shapes, including:

- OpenAI/Anthropic keys (`sk-...`, `sk-or-v1-...`)
- GitHub tokens (`ghp_`, `gho_`, `github_pat_`)
- GitLab tokens (`glpat-`)
- AWS access keys (`AKIA...`)
- Bearer tokens
- `*_API_KEY=`, `*_TOKEN=`, `*_SECRET=` assignments
- Private key blocks

Matches become stable typed markers such as `«redacted:openai-api-key»`. The manifest
records the policy:

```toml
[privacy]
redact = true
extra_patterns = []
store_home_paths = true
```

The current scanner uses Kingfisher's built-in rule catalog; `extra_patterns` is
reserved for future custom rules. The CLI scan pipeline always redacts. See
[Privacy and redaction](../reference/privacy.md) for the full picture.

## What gets stored

A session record preserves:

- source kind and source identity
- project, working directory, agent, model provider, and model ID
- start/end timestamps
- token usage and cost (cost as a decimal string)
- messages with roles, sequence, parent links, and timestamps
- parts: text, thinking, tool calls (name, arguments, call ID), tool results
  (including error flags), and media references
- parent/root session IDs for sub-agent topology

Binary media is never inlined in records. It is stored once by content hash in
zstd-compressed packs under `media/`, with `media.index.jsonl` mapping hashes to pack,
offset, and length.

## Verify the result

```bash
atrain status          # staging vs sealed vs query-db health
atrain verify          # re-hash every indexed shard against the catalogs
atrain query rebuild   # refresh the disposable query database
atrain ls --limit 10
```

If a scan produced nothing, check that the configured root exists and contains
`.jsonl` session files, then run `atrain doctor`.

Next: [Browsing and filtering](browse.md).
