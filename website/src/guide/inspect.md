# Inspecting a session

`atrain show` renders one session timeline. Pass a full session ID or any unique
prefix; an ambiguous prefix is rejected with a list count, and a missing ID is an
integrity error.

## Text timeline

```bash
atrain show 814267d3
```

```text
session 814267d3-31d3-5e96-b9fd-14f4e193aa06 | Synthetic session 1 | started 2026-10-27T14:04:12.000Z | example / synthetic-model
  [0] user        2026-10-27T14:04:12.000Z
      text: Hello atrain! This is synthetic session 1 with unique marker SYNTH-UNIQUE-1.
  [1] assistant   2026-10-27T14:04:13.000Z
      thinking: Thinking about synthetic session 1...
      text: Synthetic response 1: all systems nominal.
```

The first line is the session header: ID, title, start time, model provider/model.
Messages are numbered by `seq`; parts are indented under their message and labelled by
kind (`text`, `thinking`, `tool_call`, `tool_result`, ...).

Tool parts include the tool name and call ID, and failed results are marked
`[ERROR]`. Long text is truncated to 100 characters in this view; use `--format json`
or `--format jsonl` for the full content.

## JSON and JSONL

```bash
atrain show 814267d3 --format json    # pretty-printed array of canonical records
atrain show 814267d3 --format jsonl   # one canonical record per line
```

`jsonl` is the canonical line format used inside shards. It is stable, sorted, and
re-importable via canonical export/import workflows.

## Global JSON mode

`--json` owns stdout and returns the records inside the standard envelope:

```bash
atrain show 814267d3 --json
```

```json
{
  "ok": true,
  "command": "show",
  "data": {
    "session_id": "814267d3-...",
    "shard": "shards/2026/12/....jsonl.zst",
    "records": [ ... ]
  },
  "warnings": [],
  "errors": []
}
```

## Where the data comes from

`show` resolves the session through `atrain.sessions.jsonl`, finds its shard in
`atrain.index.jsonl`, and streams the records directly from the shard. It does not
require the query database, so it still works after deleting `.atrain/query.db`. The
shard remains the source of truth.

## Compare two sessions

```bash
atrain diff <session-a> <session-b>
```

The diff is structural: it aligns turns and tool sequences, marks aligned turns as
`same` or `changed` (with a text-similarity score), and reports unaligned turns as
`only-A` or `only-B`. It is useful for comparing two runs of the same prompt or for
checking whether a retry changed tool behavior.

Next: [Terminal UI](tui.md).
