# atrain fixtures

Small, **anonymized and synthetic** test inputs. Everything here is fake:
fake paths (`/home/dev/...`), fake IDs, fake models, and fake secrets that are
obviously not real. **Never commit real session data or real credentials.**

## Strategy

- **Pi/PiG JSONL** (`pi/`, `pig/`): hand-built session v3 files covering every
  observed event type (`session`, `model_change`, `thinking_level_change`,
  `message`, `context_edit`), roles (`user`, `assistant`, `system`,
  `toolResult`), and content parts (`text`, `thinking`, `toolCall`, `image`).
  PiG fixtures include an embedded base64 image because images dominate the
  real PiG corpus.
- **Parser edge cases** (`pi/.../edge-cases.jsonl`): an unknown future event
  type, string message content, a malformed JSON line, and a truncated final
  line without a trailing newline. Adapters must quarantine/report unknown
  data, never crash or silently drop.
- **Secrets** (`secrets/`): a session whose tool output contains fake provider
  keys, GitHub tokens, AWS-style keys, Bearer headers, `*_API_KEY=`-style env
  lines, and a fake private key block. Redaction tests assert none of these
  strings appear in staging, shards, the query DB, FTS, or logs.
- **opencode** (`opencode/`): three synthetic SQLite DBs produced by
  `tools/make_fixtures.py`:
  - `legacy.db` — legacy `project/session/message/part` tables only.
  - `v2.db` — `session_v2/session_message/session_part` only.
  - `both.db` — both families with overlapping session/message IDs (the
    migration-era duplication the adapter must reconcile).
  All three also contain `account`/`credential` tables with fake
  `DO_NOT_INGEST` rows: adapters use a field/table **allowlist** and must
  never read them.
- **Cursor / Copilot (experimental)** (`cursor/`, `copilot/`): synthetic
  Claude-compatible JSONL built from *documented* formats — neither tool's
  store has been observed on a real install yet (the observation gate in
  `doc/cursor-copilot-plan.md` is still open). Field names mirror the
  Claude Code layout; treat any mismatch as parser leniency debt, not as
  evidence the real format matches.
- **Oversized payloads**: NOT committed. `tools/gen_oversized_payload.py`
  generates deterministic diff-shaped text (mimicking opencode's ~79 MB
  `summary.diffs` rows) at test time, so normal CI stays small.

## Regenerating

```sh
python3 tools/make_fixtures.py          # regenerates JSONL + opencode DBs
python3 tools/gen_oversized_payload.py --bytes 8388608 --seed 11147771 --out /tmp/big.txt
```

The generators are deterministic; rerunning produces identical fixtures.