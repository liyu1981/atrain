# Research notes — observed agent session sources

These notes record what was inspected while planning atrain. They are evidence for the
adapter design in `doc/plan.md`. All observations are from this machine on 2026-12-10.

---

## 1. pi and pi-in-go (PiG)

### Locations

```
~/.pi/agent/sessions/<project-slug>/*.jsonl     # pi
~/.pig/agent/sessions/<project-slug>/*.jsonl    # pi-in-go / PiG
```

Project slug example: `--home-yli-atrain--` (a flattened absolute cwd path).

### Scale

| Source | Files | Size |
|---|---:|---:|
| pi | 203 | ~211 MB |
| PiG | 167 | ~600 MB |

### Format

Append-only JSONL. First line is a session header:

```json
{"type":"session","version":3,"id":"01a25d7b-...","timestamp":"2026-12-10T01:04:55.889Z","cwd":"/home/yli/atrain"}
```

Observed top-level event types across a 60-file pi sample:

| Type | Count |
|---|---:|
| `message` | 17,929 |
| `model_change` | 129 |
| `thinking_level_change` | 65 |
| `session` | 60 |
| `context_edit` | 3 |

Message roles:

| Role | Count |
|---|---:|
| `toolResult` | 9,065 |
| `assistant` | 8,061 |
| `user` | 791 |
| `system` | 12 |

Content part types:

| Part | Count |
|---|---:|
| `text` | 12,375 |
| `toolCall` | 9,071 |
| `thinking` | 6,660 |
| `image` | 31 |
| string content | 12 |

### Message shapes

Assistant message (abridged):

```json
{
  "role": "assistant",
  "content": [
    {"type": "thinking", "thinking": "...", "thinkingSignature": "reasoning_content"},
    {"type": "toolCall", "id": "call_00_...", "name": "bash",
     "arguments": {"command": "cd /home/yli/pigpen && git status", "timeout": 30}},
    {"type": "text", "text": "..."}
  ],
  "api": "openai-completions",
  "provider": "opencode-go",
  "model": "deepseek-v4.1-flash",
  "usage": {
    "input": 1666, "output": 205,
    "cacheRead": 0, "cacheWrite": 0,
    "reasoning": 65, "totalTokens": 1871,
    "cost": {"input": 0.0002499, "output": 0.000123, "total": 0.0003729,
             "totalFromProvider": false}
  },
  "stopReason": "toolUse",
  "timestamp": 1793109792701,
  "responseId": "...",
  "rawStopReason": "tool_calls",
  "durationMs": 3987,
  "thinkingLevel": "high"
}
```

Tool result:

```json
{
  "role": "toolResult",
  "toolCallId": "call_00_...",
  "toolName": "bash",
  "content": [{"type": "text", "text": "..."}],
  "isError": false,
  "durationMs": 60,
  "timestamp": 1793109796752
}
```

Notes:

- Images are embedded as base64 in `image` parts. These are the main reason to use
  content-addressed blobs rather than plain text columns.
- Session events also include `model_change` / `thinking_level_change` outside messages,
  linked by `id`/`parentId` and ISO timestamps.
- pi and PiG use the same v3 format, so one adapter with a source-kind parameter is
  sufficient. A future format change should be detected by the `version` field.
- Usage is already normalized (input/output/cache/reasoning/cost), which maps directly
  to the canonical message columns.
- Timestamps appear in both ISO strings (events) and epoch milliseconds (messages).

### Images dominate PiG

- 866 embedded images, 316.7 MB of base64 in JSONL, **237.5 MB decoded**.
- 846 unique images, 226.9 MB unique bytes; duplication is only ~4.5%.
- zstd on the decoded image bytes is only **1.05x** — they are already compressed
  PNG/JPEG.
- Decoding base64 alone saves ~25% before any compression. This is why media needs a
  separate policy and why the PiG JSONL ratio is much worse than pi's.

---

## 2. opencode

### Location

```
~/.local/share/opencode/opencode.db
~/.local/share/opencode/opencode.db-wal
~/.local/share/opencode/opencode.db-shm
~/.local/share/opencode/storage/session_diff/*.json
```

DB size observed: ~1.3 GB, plus ~15 MB WAL. `storage/` is ~11 MB / 93 files.

### Scale

| Table | Rows |
|---|---:|
| `project` | 32 |
| `session` | 342 |
| `session_v2` | 377 |
| `message` | 37,440 |
| `session_message` | 42,889 |
| `part` | 155,947 |
| `session_part` | 3,248 |

The duplication is a migration in progress: both families contain data. The adapter must
read both and reconcile by session/message ID. `session_part` is much smaller than
`part`, so legacy `part` still holds most content.

### Relevant schema (abridged)

Legacy family:

- `project(id, worktree, vcs, name, time_created, time_updated, ...)`
- `session(id, project_id, parent_id, slug, directory, title, version, time_created,
  time_updated, agent, model, cost, tokens_*, metadata, ...)`
- `message(id, session_id, time_created, time_updated, data JSON)`
- `part(id, message_id, session_id, time_created, time_updated, data JSON)`

v2 family:

- `session_v2(id, project_id, workspace_id, parent_id, fork_session_id, slug, directory,
  title, version, cost, tokens_*, agent, model, time_created, time_updated, ...)`
- `session_message(id, session_id, type, seq, time_created, time_updated, data JSON)`
- `session_part(message_id, session_id, ordinal, type, call_id, time_created,
  time_updated, data JSON)`

Other tables include `session_share`, `todo`, `permission`, `workspace`, `account`,
`credential`, `control_account`, `account_state`, `instruction_*`, `blob*`, `event`,
`job`, `automation`. **Credential/account tables must never be ingested.**

### Row shapes

Legacy `message.data`:

```json
{"role":"user","time":{"created":1772509563114},
 "summary":{"diffs":[]},"agent":"build",
 "model":{"providerID":"opencode","modelID":"big-pickle"}}
```

Legacy/v2 `part.data`:

```json
{"type":"text","text":"hi"}
{"type":"step-start"}
{"type":"reasoning","text":"...","metadata":{"anthropic":{"signature":"..."}},
 "time":{"start":1772509569318,"end":1772509570073}}
```

Tool calls and results are encoded in `part` data with types such as `tool` /
`tool-invocation` and `callID`; the adapter should map these into canonical
`tool_calls` while preserving the raw JSON.

### Large-payload findings

- `message.data` has single rows up to **79.8 MB**, caused by user messages carrying
  `summary.diffs` patches. These must be chunked/compressed, not treated as normal rows.
- 3,149 summary/diff occurrences contain ~519.9 MB of patch text (1,839 unique).
  This is the largest compressible block in opencode.
- 37,421 `tool` parts total ~219 MB; the largest is ~440 KB, p99 ~54 KB.
- 10,108 `patch` parts total ~13 MB.
- Legacy `message` and v2 `session_message` are not byte-identical duplicates, so the
  adapter must reconcile by session/message ID rather than content hash alone.
- DB pragmas observed: page_size 4096, page_count 316,098, freelist 3,547, WAL mode.

### Operational issues observed

- A read-only `sqlite3 "file:opencode.db?mode=ro"` query failed with `database is
  locked` while opencode was running.
- Recent data may live only in the WAL; opening with `immutable=1` would miss it.
- Safe strategies: busy timeout + retry, SQLite backup API, or copying
  `opencode.db` + `-wal` + `-shm` to a temp directory and reading the copy.
- Do not write to opencode's DB. Never run `VACUUM` or checkpoint against it.
- `session_diff` files are keyed by session ID and can optionally enrich summary/diff
  metadata; they are not required for the core trajectory.

---

## 3. Compression measurements

Run with zstd 1.5.5 on the current corpus.

| Input | Raw | zstd 1 | zstd 3 | zstd 9 | zstd 19 |
|---|---:|---:|---:|---:|---:|
| `cat pi/*.jsonl` | 210.9 MB | 51.5 MB | 44.4 MB | 38.0 MB | 33.6 MB (~100 s) |
| `cat pig/*.jsonl` | 627.6 MB | — | 313.5 MB | 297.2 MB | — |
| `opencode.db` | 1.29 GB | 266.3 MB | 193.0 MB | 146.8 MB | — |

Other observations:

- Compressing each pi file separately totals 46.5 MB at level 3 vs 44.4 MB for the
  concatenated stream — per-file/per-session compression costs only ~5%.
- A 64 KiB zstd dictionary trained on 64 KiB samples improved 1.35 MB → 1.15 MB
  (~15%) on that sample set. Useful for small messages/tool results.
- PiG's 297 MB at level 9 is mostly the 227 MB of unique image bytes. Text-only PiG
  would behave like pi.
- The opencode DB compresses 8.8x because it is mostly JSON text and patches; the
  SQLite page overhead and free pages are a small fraction.
- Projected normalized archive: **~450–500 MB with images**, **~150–250 MB without**.
  This is under 2 GB but far too large to re-upload per scan.
- Therefore the commit unit must be append-only, not a rewritten whole DB. A 64 MB
  compressed shard target keeps every LFS object small; with session accumulation,
  uploads happen only when a shard seals, not on every scan.

---

## 4. Implications for the canonical model

1. **Two parser families are enough for v1**: JSONL event streams and SQLite row stores.
   The canonical model can absorb both without source-specific columns.
2. **Preserve part order and raw JSON**. opencode mixes text, reasoning, step markers,
   and tool invocations in an ordered `part` list; pi does the same in `content[]`.
3. **Images and huge tool outputs need special handling**: decode base64, store media in
   separate binary packs, and split oversized text into ordered chunk records. One JSON
   line per raw payload is not safe.
4. **IDs are stable in both sources**, so deterministic atrain IDs are feasible.
5. **Timestamps mix formats and units**; normalize to UTC ms and keep raw metadata.
6. **Session topology exists** in both (`parentId`, `parent_id`, forks); store it, but
   do not assume a tree is complete.
7. **Token/cost data is inconsistent across sources**; keep nullable columns and never
   derive cost when the source reports zero.
8. **Credential tables and auth files are adjacent** to the useful data; use allowlists.

---

## 5. Commands used for this research (for reproducibility)

- `find ~/.pi/agent/sessions -name '*.jsonl' | wc -l`, `du -sh ~/.pi/agent/sessions`
- Same for `~/.pig/agent/sessions`.
- Python line scan over JSONL to count event types, roles, and part types.
- `sqlite3` `.tables`, `.schema`, row counts, and sample `message`/`part` rows.
- `cargo --version` (1.102.0), `rustc --version` (1.100.1), `git lfs version` (3.5.1),
  `sqlite3 --version` (3.45.1).

---

## 6. Web viewer Phase 0 spikes (2026-12-15)

Spikes for `doc/web-app-plan.md` §8 (phases 0–5 implemented in `web_viewer/`).

1. **wasm32 build of core logic.** `atrain-core` compiled for
   `wasm32-unknown-unknown` after gating the SQLite/secret-scanner half behind a
   default `native` feature (`rusqlite`, `kingfisher-scanner`, and the modules
   that depend on them: `query`, `search`, `listing`, `annotations`, `rollup`,
   `opencode*`, `redact`, `doctor`, `pipeline`, `repair`, `status`). The pure
   model/canonical/archive/project modules compile cleanly; `zstd`, `blake3`,
   `serde_json` all work. `uuid` needs its `js` feature on wasm32.
   `crates/atrain-wasm` exposes `project_shard` (compressed shard bytes →
   JSON rows), `decompress_shard_bytes` and `file_sha256`. A 4 MB shard
   (~30 MB uncompressed) projects in ~0.7 s in Node.
2. **wa-sqlite prebuilt lacks FTS5.** `wa-sqlite@1.0.0` from npm answers
   `no such module: fts5` on `CREATE VIRTUAL TABLE ... USING fts5`. Rebuilt
   the async build from source (upstream commit `205eed58`) with
   `-DSQLITE_ENABLE_FTS5` via the `emscripten/emsdk` Docker image; vendored in
   `web_viewer/vendor/wa-sqlite`. FTS5 `snippet()`/`bm25()` queries match the
   CLI results.
3. **OPFS without COOP/COEP.** wa-sqlite's VFS comparison shows all its OPFS
   VFSs have no COOP/COEP requirements (they use sync access handles inside a
   worker, not SharedArrayBuffer). The app chose the simpler header-independent
   path: **MemoryVFS + OPFS file persistence** (write `db.exportBytes()` to
   `query.db`, reload with `initialBytes`). This keeps writes fast, runs in
   the window, and matches the "query DB is disposable" design. Entire DB is
   in wasm memory while open — acceptable for the archive sizes tested
   (68 MB DB / 4 shards).
4. **GitHub CORS (browser-path confirmed by header checks + Node fetch).**
   `raw.githubusercontent.com` (`*`), `media.githubusercontent.com` (`*`,
   Range/206) and `api.github.com` (`*`, ETag exposed) are usable;
   `codeload.github.com` is not. Bonus finding: raw and media both resolve
   `HEAD` to the default branch, so the viewer needs **no GitHub API calls and
   no auth** — catalogs and LFS pointers come from raw, LFS blobs from media.
5. **Toolchain.** Vite 8.4, TypeScript 7.0.2 (`tsc --noEmit` works), TanStack
   Start 1.170 static/SPA export, Tailwind 4.3, Glisse 1.0.2 and Jotai 3 all
   installed and the static build + prerender succeeds.

### Golden parity test

`web_viewer/tests/golden.test.ts` rebuilds the archive's query DB through the
CLI and through `atrain-wasm` + wa-sqlite, then compares all six projected
tables (`shards`, `sessions`, `session_events`, `messages`, `parts`,
`parts_fts`) row-for-row. Only intentional deviation: the viewer stores the
real `shards.uncompressed_bytes` (the CLI leaves it 0); the viewer does not
create annotation tables.

## DeepSeek Harness (dsh) — open-source schema review (2026-12, no API key)

Source: `git clone https://github.com/deepseek-ai/deepseek-harness` (shallow),
plus deepseek-harness.github.io. No install/run; schema read from code.

- Home: `$DSH_HOME` else `~/.dsh` (`packages/util/home-paths`); sessions under
  `<home>/sessions/`.
- JSONL persistence layout
  (`packages/session/session-persistence-jsonl/src/format.ts`):
  `<root>/<projectKey(cwd)>/<encodedSessionId>/session[.vN].jsonl[.zstd]`;
  v0 generation is `session.jsonl`, later ones `session.vN.jsonl`; optional
  `.zstd` compression suffix; `_no-cwd` project dir when cwd is absent.
- Header line: `{type:'session', version, id, createdAt(ms), cwd?,
  parentSession?, isSeeded, origin?, delegationDepth, agentPreset?}`; retired
  `sandboxMode`/`approvalPolicy` fields are refused on read.
- Event envelope: `{type, seq, time(ms), data, ignorable?}`; vocabulary from
  generated `KNOWN_SESSION_EVENT_TYPES` (`packages/core/session/src/
  known-event-types.ts`): `assistant/message`, `assistant/attempt`,
  `command/run`, `command/done`, `session/title`, `compaction/*`,
  `approval/*`, `model/selection`, `request/header`, `llm/retry*`, …
  Unknown *required* types make the harness refuse reconstruction; `ignorable:
  true` marks skippable records. atrain's parser keeps lenient skip+warn.
- Message content blocks: `text` / `reasoning` / `tool-call` on message
  events; token usage (`TokenUsage`) on step/attempt data; title via
  `session/title`; no git branch/repo in the header.
- A SQLite persistence backend also exists (`packages/session/
  session-persistence-sqlite`); out of scope for the v1 adapter.
- Fixture strategy: synthesize from the published schema /
  `benchmarks/session-corpus/` shapes; real-session validation best-effort.
