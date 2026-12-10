# Exporting

`atrain export` writes a session, or a filtered set of sessions, as Markdown, JSON, or
canonical JSONL. Exports are read-only: they never modify the archive.

## One session

```bash
atrain export 814267d3                  # Markdown timeline (default)
atrain export 814267d3 --format json    # pretty-printed record array
atrain export 814267d3 --format jsonl   # canonical record stream
```

Markdown is a readable timeline with a session header, message headings, thinking in
collapsible blocks, and tool calls/results as quoted blocks. It is a good format for
sharing or pasting into an issue.

## Write to a file

```bash
atrain export 814267d3 --out exports/session.md
atrain export 814267d3 --format jsonl --out exports/session.jsonl
```

The parent directory must exist. Without `--out`, the export goes to stdout, so it
composes with normal shell tools:

```bash
atrain export 814267d3 | less
atrain export 814267d3 --format jsonl | jq -c 'select(.type == "part")'
```

## Filtered set

Omit the session argument to export a filtered set:

```bash
atrain export --source pi --format jsonl --max-sessions 100 --out exports/pi.jsonl
atrain export --model claude-sonnet-4 --format md --out exports/claude.md
```

| Flag | Meaning |
|---|---|
| `--source <kind>` | Restrict to a source kind |
| `--model <id>` | Restrict to a model ID |
| `--max-sessions <n>` | Cap the number of sessions (default 100) |
| `--out <path>` | Write to a file instead of stdout |

## Canonical exports

`--canonical` forces the exact canonical JSONL record stream, regardless of
`--format`:

```bash
atrain export 814267d3 --canonical --out exports/session.canonical.jsonl
```

Canonical lines are stable, sorted-key JSON. Re-importing them produces identical
logical records, verified by session hash. This is the format to use for long-term
portability, tooling, or feeding another archive.

> `--format jsonl` also emits the canonical stream. `--canonical` is useful when you
> want to be explicit or when another flag would otherwise select a different format.

## Export vs. backup

Export is for sharing and interchange. For backup, copy the repository (including
shards and LFS objects) or push it to a remote. Exports do not preserve media packs;
they reference media by ID.

Next: [Git automation](git-automation.md).
