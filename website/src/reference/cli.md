# CLI reference

`atrain` contains both the CLI and the TUI.

```text
atrain [GLOBAL OPTIONS] <COMMAND>
```

## Global options

| Option | Meaning |
|---|---|
| `--repo <path>` | Repository root (default: current Git worktree root) |
| `--json` | Emit the stable JSON envelope on stdout |
| `--quiet` | Suppress non-error human output |
| `-h`, `--help` | Print help |
| `-V`, `--version` | Print version |

Every command accepts `--repo`, `--json`, and `--quiet`. Exit codes are documented in
[JSON output and exit codes](json-exit-codes.md).

## Commands

### `init`

```bash
atrain init [--git-lfs]
```

Creates `atrain.toml`, `.gitignore` entries, `.gitattributes`, the catalog files, and
`.atrain/` local state. `--git-lfs` runs `git lfs install` and tracks shard/media
patterns when `git-lfs` is available.

### `stage-synthetics`

```bash
atrain stage-synthetics [--sessions N]
```

Stages `N` deterministic synthetic sessions (default 3) for demos and tests. This is
not the real ingest path.

### `seal`

```bash
atrain seal [--max-sessions N] [--dry-run]
```

Seals staged sessions into immutable shards and appends catalog lines.
`--max-sessions` caps the number of sessions sealed in one run. `--dry-run` prints the
plan and writes nothing.

### `status`

```bash
atrain status
```

Reports staging bytes/records/sessions, shard and catalog counts, query-db row counts,
the seal trigger, and warnings. JSON data is the `status::snapshot` object.

### `doctor`

```bash
atrain doctor [--fix]
```

Checks local state, manifest/catalog drift, and shard integrity. `--fix` applies safe
repairs (creating missing local state).

### `verify`

```bash
atrain verify
```

Re-hashes every indexed shard against the catalogs and checks headers/footers. An
integrity failure exits with code 3.

### `query rebuild`

```bash
atrain query rebuild
```

Deletes and rebuilds `.atrain/query.db` from all shards.

### `ls`

```bash
atrain ls [OPTIONS]
```

| Option | Default | Meaning |
|---|---|---|
| `--limit <n>` | 50 | Maximum rows |
| `--offset <n>` | 0 | Skip rows for pagination |
| `--source <kind>` | — | Source kind |
| `--project <id>` | — | Exact project ID |
| `--model <id>` | — | Exact model ID |
| `--since <epoch-ms>` | — | Started at/after |
| `--until <epoch-ms>` | — | Started at/before |
| `--title <text>` | — | Case-insensitive title substring |
| `--sort <order>` | `started_desc` | `started_desc`, `started_asc`, `title_asc` |

### `search`

```bash
atrain search <query> [OPTIONS]
```

| Option | Default | Meaning |
|---|---|---|
| `--limit <n>` | 20 | Maximum hits |
| `--offset <n>` | 0 | Skip hits |
| `--source <kind>` | — | Source kind |
| `--session <id>` | — | One session |
| `--role <role>` | — | Message role |
| `--kind <kind>` | — | Part kind |

The query is an FTS5 match expression. Use `"*"` to match everything and quote terms
containing punctuation.

### `show`

```bash
atrain show <session-prefix> [--format text|json|jsonl]
```

Renders one session timeline. The default is `text`; `json` prints a pretty record
array; `jsonl` prints the canonical record stream. `--json` returns the records inside
the standard envelope instead.

### `stats`

```bash
atrain stats
```

Prints shard/session/record/storage counts and, when the query database exists,
rollups by day/source/project/model and tool usage.

### `export`

```bash
atrain export [<session-prefix>] [OPTIONS]
```

| Option | Default | Meaning |
|---|---|---|
| `--format <fmt>` | `md` | `md`, `json`, `jsonl` |
| `--canonical` | off | Force the canonical JSONL stream |
| `--out <path>` | stdout | Write to a file |
| `--source <kind>` | — | Filter for a set export |
| `--model <id>` | — | Filter for a set export |
| `--max-sessions <n>` | 100 | Cap a set export |

### `annotate`

```bash
atrain annotate <session-prefix> (--tag <tag> | --note <text>)
```

Appends to `annotations.jsonl`. `--tag` and `--note` conflict in one invocation.

### `annotations`

```bash
atrain annotations [--session <id>] [--kind tag|note] [--value <text>]
```

Lists annotations. Filters compose.

### `diff`

```bash
atrain diff <session-a> <session-b>
```

Structural comparison of turn/tool sequences.

### `git`

```bash
atrain git save [--push]
atrain git commit
atrain git sync
atrain git check
atrain git hook-install
atrain git hook-uninstall
```

See [Git automation](../guide/git-automation.md).

### `repair`

```bash
atrain repair
```

Drops corrupt or missing shards and their catalog lines, then rebuilds the query
database. Good shards and media packs are untouched. It reports exactly what was
removed.

### `tui`

```bash
atrain tui [--repo <path>] [--no-color] [--print-keys]
```

Starts the terminal UI. `--print-keys` prints the keymap and exits without needing a
TTY. See [Terminal UI](../guide/tui.md).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Runtime / IO / parse error |
| 2 | Usage or config error |
| 3 | Integrity error |
| 4 | Git / LFS precondition |
| 5 | Seal aborted |

Next: [JSON output and exit codes](json-exit-codes.md).
