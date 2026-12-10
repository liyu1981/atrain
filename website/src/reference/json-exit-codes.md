# JSON output and exit codes

Every command supports `--json` for scripting. The contract is deliberately small and
stable.

## The envelope

On success:

```json
{
  "ok": true,
  "command": "ls",
  "data": { "...": "..." },
  "warnings": [],
  "errors": []
}
```

On failure:

```json
{
  "ok": false,
  "command": "verify",
  "data": null,
  "warnings": [],
  "errors": ["integrity: shard ... does not match catalog"]
}
```

| Field | Meaning |
|---|---|
| `ok` | Whether the command succeeded |
| `command` | Stable command name (for example `query-rebuild`) |
| `data` | Command-specific payload; `null` on failure |
| `warnings` | Non-fatal messages |
| `errors` | Fatal error strings; empty on success |

`--json` owns **stdout**: progress and human output go to stderr, and the JSON envelope
is the only thing on stdout. This makes it safe to pipe into `jq`.

## Examples

```bash
atrain status --json | jq '.data.staging'
atrain ls --source pi --json | jq -r '.data.sessions[].session_id'
atrain search '"timeout"' --json | jq '.data.hits | length'
atrain show 814267d3 --json | jq '.data.records | length'
```

Check success in a script:

```bash
if atrain verify --json | jq -e '.ok' >/dev/null; then
  echo "archive is healthy"
else
  echo "archive needs attention"
fi
```

## Exit codes

| Code | Meaning | Typical cause |
|---|---|---|
| `0` | Success | Command completed |
| `1` | Runtime / IO / parse | Missing file, malformed JSON, time parse |
| `2` | Usage or config | Bad flag, missing `atrain.toml`, invalid manifest |
| `3` | Integrity | Corrupt shard, catalog mismatch, unknown session |
| `4` | Git / LFS precondition | Preflight failure, LFS not tracked, lock held |
| `5` | Seal aborted | Seal safety rail tripped |

`--json` does not change the exit code. A failed command still exits non-zero even
though it prints a valid envelope.

## Human output

Without `--json`, commands print readable text or pretty JSON depending on the
command. `--quiet` suppresses non-error output; errors still go to stderr. Progress
messages are written to stderr, so redirecting stdout never loses them.

## Stability

- Command names and envelope keys are stable.
- `data` shapes are documented per command where they are public (`status`, `ls`,
  `search`, `show`, `stats`, `export`, `git`).
- New fields may be added; consumers should ignore unknown keys.
- Exit codes are part of the contract; scripts may rely on them.

Next: [Archive format](archive-format.md).
