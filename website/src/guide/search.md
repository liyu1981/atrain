# Searching

`atrain search` runs SQLite **FTS5** full-text search over indexed part text and tool
names, ranked by BM25 and returned with snippet context. The query database is created
automatically if it is missing.

## Basic search

```bash
atrain search "parse error"
```

```text
2026-11-02T09:14:03.000Z  [pi] 0f4c...  ...the parser returned a [parse error] while reading...
```

Each hit prints the timestamp, source kind, session ID, and a snippet with the match
bracketed.

## FTS5 query syntax

The query is passed to SQLite FTS5, so the full expression language is available:

```bash
atrain search 'parser AND error'
atrain search 'parser OR tokenizer'
atrain search '"exact phrase"'
atrain search 'tool:*'
```

Quote anything containing FTS operators or punctuation:

```bash
atrain search '"sk-or-v1"'
atrain search '"2026-11-01"'
```

Use `"*"` to match everything (useful with filters):

```bash
atrain search '*' --source opencode --limit 50
```

> **Common error:** a bare hyphenated term such as `SYNTH-UNIQUE` is parsed as an
> expression and fails with `no such column: UNIQUE`. Quote it: `'"SYNTH-UNIQUE"'`.

## Filtering hits

| Flag | Meaning |
|---|---|
| `--source <kind>` | Restrict to `pi`, `pig`, `opencode`, ... |
| `--session <id>` | Restrict to one session |
| `--role <role>` | Restrict to message roles such as `user` or `assistant` |
| `--kind <kind>` | Restrict to part kinds such as `text`, `thinking`, `tool_call`, `tool_result` |
| `--limit <n>` | Maximum hits (default 20) |
| `--offset <n>` | Skip hits for pagination |

Examples:

```bash
# Tool calls named bash
atrain search bash --kind tool_call

# What the user asked, across all sources
atrain search '"deploy"' --role user --limit 50

# Search one long session
atrain search '"timeout"' --session 814267d3

# Page through everything
atrain search '*' --limit 100 --offset 100
```

## JSON output

```bash
atrain search '"parse error"' --json
```

```json
{
  "ok": true,
  "command": "search",
  "data": {
    "hits": [
      {
        "session_id": "0f4c...",
        "source_kind": "pi",
        "role": "assistant",
        "kind": "text",
        "timestamp": 1793610843000,
        "snippet": "...the parser returned a [parse error] while reading..."
      }
    ],
    "shown": 1
  },
  "warnings": [],
  "errors": []
}
```

## Tips for large archives

- Filter first (`--source`, `--session`, `--kind`), then paginate.
- Use `--limit` even when you expect few hits; the query still ranks and snippets.
- `atrain query rebuild` recreates the FTS index from shards if the database is stale
  or corrupt. The search results are identical after a rebuild.

Next: [Inspecting a session](inspect.md).
