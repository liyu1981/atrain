# Plan: Claude Code, Codex, and Antigravity sources

Status: **implemented** (phases C1–C5). Scope: add three source adapters
(claude-code, codex, antigravity) to the existing ingest pipeline without
changing the archive, query, or seal contracts. Claude Code remains
observation-gated: its parser follows the documented format until a real
install can be captured.

## 0. Current adapter architecture (baseline)

- `SourceKind` enum (`pi`, `pig`, `opencode`) in `crates/atrain-core/src/adapter.rs`.
- `SourceAdapter` trait: `kind()`, `root()`, `discover()`, `read_session()`.
  Discovery never parses bodies; cursors compare (size, mtime, inode).
- `PiAdapter` parses pi/PiG v3 JSONL; opencode lives in `opencode.rs` /
  `opencode_map.rs` (SQLite snapshot, allowlisted tables).
- Per-committer config: `[sources.<hash>.<kind>]` with `enabled` + optional
  root/extra_roots; missing section ⇒ well-known default root.
- Canonical records, redaction (`«redacted:kind»`), media packs, and the
  disposable query DB are source-agnostic; adapters only produce fragments.
- Fixtures are anonymized/synthetic (`fixtures/`); every adapter ships
  parse tests plus a stage→seal→verify round-trip.

New adapters slot into this shape exactly; nothing in `seal`/`query`/`git`
changes.

## 1. Observed source formats

### 1.1 Codex CLI — observed on the dev machine (2026-12-16, cli_version 0.45.0-alpha.5)

- Root: `~/.codex/sessions/YYYY/MM/DD/rollout-<ISO-ts>-<uuid>.jsonl`.
- Line envelope: `{timestamp, type, payload}` with observed types:
  - `session_meta` → `{id, timestamp, cwd, git{branch, commit_hash,
    repository_url}, originator, source, cli_version, instructions}`.
  - `response_item` → payload `{type: "message", role: user|assistant,
    content: [{type: input_text|output_text, text}]}`; other response_item
    payload kinds (function_call / function_call_output / reasoning /
    token_count / compaction) are expected in longer sessions.
  - `event_msg` → e.g. `{kind: "user_message", message}`.
  - `turn_context` → `{model, cwd, effort, sandbox_policy, approval_policy}`.
- **Never read** `~/.codex/auth.json` or any credential file (allowlist rule).

### 1.2 Antigravity CLI — observed on the dev machine

- Root: `~/.gemini/antigravity-cli/brain/<conversation-uuid>/.system_generated/logs/`
  with `transcript.jsonl` (chosen), `transcript_full.jsonl` and
  `chunks/…/…jsonl` (duplicates — ignored), plus `steps/<n>/output.txt`
  tool-output artifacts (optional enrichment, not required in v1).
- Line: `{step_index, source: USER_EXPLICIT|MODEL, type: USER_INPUT|
  PLANNER_RESPONSE|GENERIC|…, status, created_at, content?, thinking?,
  tool_calls?}`.
- `cache/conversation_metadata.json` → per-conversation `{Title, Preview,
  NumSteps, WorkspaceURIs, UpdatedAt}` for title/project.
- The Antigravity **IDE** (non-CLI) stores elsewhere; out of scope until a
  machine with the IDE is available. Same adapter slot, separate discovery.

### 1.3 Claude Code — NOT observed (not installed on the dev machine)

Expected from public documentation/community format (unverified):

- Root: `~/.claude/projects/<path-slug>/<session-uuid>.jsonl`.
- Lines: `type: user|assistant|summary|system`; assistant `message.content`
  blocks `text` / `thinking` / `tool_use` / `tool_result`; fields
  `uuid`, `parentUuid`, `sessionId`, `cwd`, `gitBranch`, `timestamp`;
  `isSidechain` marks sub-agent runs.
- **Gate:** an observation phase must run Claude Code once on a test machine,
  capture an anonymized transcript into `fixtures/`, and record the verified
  schema in `doc/research-notes.md` *before* the parser is written.

## 2. Canonical mapping

| Source event | Canonical record |
|---|---|
| Codex `session_meta` | session metadata (id, cwd→project, git branch, cli_version) |
| Codex `response_item.message` (user/assistant) | message + text parts |
| Codex function_call / function_call_output | tool_call / tool_result (id preserved) |
| Codex reasoning | thinking part |
| Codex `token_count` | usage (tokens); cost null unless priced |
| Antigravity `USER_INPUT` | user message (content stripped of `<ADDITIONAL_METADATA>` blocks? keep raw, redaction applies) |
| Antigravity `PLANNER_RESPONSE` | assistant message; `thinking` → thinking part; `tool_calls` → tool_call parts |
| Antigravity `GENERIC` (source MODEL, has Created/Completed + output) | tool_result part |
| Antigravity metadata `Title`/`Preview` | session title; `WorkspaceURIs[0]` → project |
| Claude `user`/`assistant` lines | messages; content blocks → text/thinking/tool_call/tool_result parts |
| Claude `summary` lines | session title |
| Claude `usage` tokens on assistant lines | usage |

All text (content, thinking, tool args, tool output) passes the existing
typed redaction. Unknown event types/payloads are skipped with a warning,
never fail the session (parser lenience for version drift).

## 3. Implementation phases

1. **C1 — Codex adapter** (data available; start here):
   `SourceKind::Codex`, default root `~/.codex/sessions`, discovery over
   `YYYY/MM/DD/rollout-*.jsonl`, parser + fixtures + tests.
2. **C2 — Antigravity adapter**: `SourceKind::Antigravity`, discovery over
   `brain/*/`+`transcript.jsonl`, join `conversation_metadata.json`,
   parser + fixtures + tests.
3. **C3 — Claude Code**: observation gate (fixtures + research notes), then
   `SourceKind::Claude`, parser + fixtures + tests.
4. **C4 — integration**: `atrain register` lists the new kinds; config
   validation; TUI + web viewer source badges/labels; docs
   (`scanning-real-sessions`, `configuration`, `cli-reference`), `llms.txt`,
   SKILL.md.
5. **C5 — real-data validation**: stage→seal→verify→export round-trips on
   machines with real sessions for each source; counts recorded.

## 4. Parser policy (shared)

- Lenient parse: unknown types skipped with warning; never abort a session.
- Redaction on by default for every text field.
- Cost/usage where the source provides tokens; otherwise null.
- No media packs in v1 for these sources (Claude base64 images, if observed,
  are deferred to a later phase).
- Privacy allowlist: never read auth/credential stores
  (`~/.codex/auth.json`, Claude credentials, Antigravity tokens).

## 5. Risks and open questions

- **Version drift**: pin observed versions in research notes; keep parsers
  tolerant; add regression fixtures per observed version.
- **Claude unobserved**: highest risk; mitigated by the C3 observation gate.
- **Antigravity IDE vs CLI**: CLI first; IDE discovery added later behind the
  same kind or a new kind if formats diverge.
- **Codex `event_msg`/`turn_context`**: decide store-vs-skip during C1
  (default: store `turn_context.model` as session metadata, skip rest).
- **Duplicate transcripts** (Antigravity `transcript` vs `transcript_full`
  vs `chunks`): read `transcript.jsonl` only; verify no data loss on a
  real conversation during C2.

## 6. Results (C5 validation)

Validated against real local sessions (2026-12-16): a scratch repo staged
5 sessions from `~/.codex/sessions` and `~/.gemini/antigravity-cli/brain`
(386 files scanned, 0 errors), sealed 1 shard, `archive verify` and
`cache rebuild` passed, and `archive ls` / `archive export` render both
kinds. Two real-data findings were fixed during validation:

- Antigravity `created_at` values omit the millisecond fraction
  (`2026-09-21T21:36:01Z`); the strict RFC 3339 parser rejected them and
  timestamps fell to epoch 0. `util::rfc3339_lenient_to_epoch_ms` now pads
  the missing fraction.
- Codex mirrors the synthetic `<environment_context>` block into
  `event_msg user_message` lines; title derivation must skip it there too,
  not only in `response_item` lines.

## 7. Order and effort

Codex (small, data available) → Antigravity CLI (small, data available) →
Claude Code (after observation gate). Each phase ends with fixtures + unit
tests + one real-data round-trip; no archive contract changes anywhere.