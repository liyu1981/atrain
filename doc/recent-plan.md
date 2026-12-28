# Plan: `atrain recent`

**Status:** plan only — no code yet.
**Related:** `doc/plan.md` (architecture), `DEV.md` (command layout), `crates/atrain-cli/src/main.rs` (command tree), `crates/atrain-cli/src/commands.rs` (command implementations), `crates/atrain-core/src/query.rs`, `staging.rs`, `pipeline.rs`, `adapter.rs`.

---

## 1. Goal

`atrain recent` returns the `n` most recent **messages** across all sessions from the acting committer's **registered sources**, spanning:

1. **sealed** messages (in shards, projected in `.atrain/query.db`)
2. **staged** messages (scanned but not yet sealed, in `.atrain/staging/sessions/*.jsonl`)
3. **not-yet-staged** messages (still sitting in the source files, past the scan cursor or never scanned)

Output is ordered **oldest → newest**. Two mutually exclusive display modes:

1. **Default: a `less`-like interactive TUI** — a scrollable document view (up/down, page up/down, search). No truncation: the full text/thinking/tool-call/tool-result of every selected message is rendered.
2. **`--no-tui`:** the same human-readable document printed whole to stdout (for piping, logs, agents).
3. **`--json`:** JSONL — one JSON object per message, with the **full** parts (text, thinking, tool_call, tool_result) inline, not the single-envelope `{ok, command, data, ...}` wrapper.

`--no-tui` and `--json` conflict (clap `conflicts_with`); the TUI mode requires a terminal and `--json`.

This is a read-style report like `atrain status`, not a mutating ingest: it does **not** advance cursors or write fragments.

---

## 2. Placement in the command tree

Top-level subcommand, next to `status`:

```
atrain recent [options]
```

Rationale: it is not a sealed-archive-only read (so not under `archive`), not local-state maintenance (so not under `cache`), and not part of the daily ingest flow. It is a repo-state read that touches sealed + staged + unstaged, so top-level (like `status`, `doctor`).

Do **not** hide it behind `ATRAIN_DEV` — `stage-synthetics` is dev-only; `recent` is a normal user command.

---

## 3. CLI interface

```
atrain recent [options]

  -n, --limit <N>          Max messages to return (default 50)
  --author-hash <HASH>     Committer (8-char lowercase hex). Default: current git user.
  --source <kind>          Restrict to one source kind (pi, pig, opencode, codex, antigravity, claude-code, deepseek-harness, ...)
  --since <epoch-ms>       Only messages at/after this timestamp
  --until <epoch-ms>       Only messages at/before this timestamp
  --session <id>           Restrict to one session (prefix match, like archive show)
  --no-tui                 Print the whole human-readable document to stdout (conflicts with --json)
  --json                   JSONL: one JSON object per message on stdout (conflicts with --no-tui)
  --repo <path>            Repository root (global, already exists)
```

`--limit`, `--since`, `--until`, `--source`, `--session` compose like `archive ls`. Output is always oldest → newest regardless of how candidates are gathered; there is no `--reverse` flag for output order (the "reverse scan" below is an internal read optimization, not a user-facing order flag).

`--no-tui` vs `--json`: declared with clap `conflicts_with` so misuse is a usage error (exit 2), matching the rule that the two are mutually exclusive. `--quiet` is dropped from this command: in TUI mode it is meaningless, and in `--no-tui`/`--json` modes the document itself is the output (a one-line summary on stderr is always suppressed, keeping stdout pure).

---

## 4. Output row

Each message produces one row carrying its **full parts** — nothing is truncated:

```rust
pub struct RecentMessage {
    pub timestamp: i64,          // epoch ms
    pub session_id: String,      // atrain session id
    pub title: Option<String>,   // session title, for the document header
    pub source_kind: String,     // pi | pig | opencode | ...
    pub source_scope: SourceScope, // Sealed | Staged | Unstaged
    pub role: String,            // user | assistant | system | tool_result
    pub message_id: String,
    pub model_id: Option<String>,
    pub parts: Vec<RecentPart>,  // full ordered parts, never truncated
}

pub struct RecentPart {
    pub kind: PartKind,          // text | thinking | tool_call | tool_result | image | other
    pub text: Option<String>,    // full text / thinking content
    pub tool_name: Option<String>,
    pub arguments: Option<Value>,// full tool-call args JSON
    pub tool_result_text: Option<String>, // full tool result content
    pub is_error: Option<bool>,
}
```

### Human-readable format (shared by TUI and `--no-tui`)

A single "document" renderer (one function, `doc::render(messages) -> Vec<Line>` or a streamed writer) is used by both the TUI and `--no-tui`, so the two modes never diverge. Per message, oldest → newest:

```
────────────────────────────────────────────────────────────────
2026-12-27T10:15:00.000Z  [sealed] pi  user  (session abc12345 · "Fix the parser")

hello world

────────────────────────────────────────────────────────────────
2026-12-27T10:15:05.000Z  [staged] pig  assistant  (session def45678)

  💭 thinking: Let me look at the parser first…

  I'll help with that.

  🔧 tool_call bash {"command": "ls"}

────────────────────────────────────────────────────────────────
2026-12-27T10:15:07.000Z  [unstaged] opencode  tool_result  (session ghi78901)

  ok
```

Rules:
- **No truncation anywhere**: full text, full thinking, full tool-call arguments (pretty-printed JSON), full tool-result text. Message separator lines between messages; a blank line between parts of the same message.
- Thinking parts are marked (`💭 thinking:` or a plain `thinking:` marker — pick one in code, prefer the plain marker to keep output copy-pasteable and ASCII-safe for logs).
- Tool calls show name + arguments; tool results show their content and an `[ERROR]` flag when `is_error`.
- Image parts render as `[image <media_id>]` (media bytes are not loaded).
- Chunked parts (`part_chunk` metadata): reassemble the text before rendering (readers already do this elsewhere; reuse).
- The document is a pure function of `Vec<RecentMessage>` — the TUI scrolls it, `--no-tui` prints it in full.

### Default TUI (less-like)

A minimal scrollable viewer built on the existing ratatui/crossterm stack (`crates/atrain-cli/src/tui/` already uses ratatui 0.30 + crossterm 0.29):

- **Document view only** — no tabs, no detail panes. The whole recent-document scrolls as one continuous view.
- **Keys:** `↑`/`↓` line scroll, `PgUp`/`PgDown` page scroll, `g`/`G` top/bottom, `q` or `Esc` quit, `/` search (incremental substring match over the document, `n`/`N` next/prev hit), `?`/`h` keybinding help, mouse wheel scroll if cheap.
- **Reuse:** `tui/search.rs` has a `SearchState` for search input/matches; `tui/keys.rs` has the keybinding reference. Either reuse `SearchState` directly or mirror its input handling — decide during implementation; the search semantics (incremental substring + next/prev) should match.
- **Terminal guard:** if stdout/stdin is not a TTY, or `NO_COLOR`-style headless CI is detected, fall back to `--no-tui` behavior automatically (print the document) instead of failing — mirroring how the TUI is already guarded. The fallback prints one stderr note.
- Render the document into a ratatui `Paragraph` with wrap; scroll offset over rendered lines. The document is at most `--limit` messages, so memory is bounded by construction (no virtualized list needed).

### `--no-tui`

Print the full document to stdout, oldest → newest, then exit. No summary line on stdout (a `showing N message(s)` note may go to stderr). Intended for piping and agent consumption.

### `--json` (JSONL)

One compact JSON object per message on stdout, oldest → newest, each carrying the **full parts** (same completeness as the human document):

```json
{"timestamp":1793...,"rfc3339":"2026-12-27T10:15:00.000Z","session_id":"sess-abc123","source_kind":"pi","source_scope":"sealed","role":"user","message_id":"...","model_id":null,"parts":[{"kind":"text","text":"hello world"}]}
{"...":"...","parts":[{"kind":"thinking","text":"Let me look…"},{"kind":"text","text":"I'll help with that."},{"kind":"tool_call","tool_name":"bash","arguments":{"command":"ls"}}]}
```

`parts` entries mirror `RecentPart`: `kind` always present; content fields (`text`, `tool_name`, `arguments`, `tool_result_text`, `is_error`) present when relevant, omitted otherwise. Chunked parts are reassembled before emission. No envelope, no extra lines on stdout — stdout is a pure JSONL stream. Summary/errors go to stderr. This is a deliberate exception to the single-envelope `emit` rule (see §9).

---

## 5. Three-tier data flow

The command gathers candidates from three tiers, then merges + caps at `n`.

### Tier 1 — sealed (query DB)

Read `messages` JOIN `sessions` (and the message's parts for full content) from `.atrain/query.db` (via `QueryDb::connect`, which auto-rebuilds when missing). Select candidates by `timestamp DESC`, LIMIT `n`, then join their parts for full text/thinking/tool-call/tool-result content. Indexed; O(n) work, no full corpus load. Reuse `listing::MessageRow`/`message_parts` or a dedicated query.

### Tier 2 — staged (fragments)

`StagingStore::list_fragments()` → for each fragment, extract `Record::Message`s. Fragments are typically few and small; load all, sort by message timestamp. Mark `source_scope = "staged"`.

### Tier 3 — unstaged (source files, not yet staged)

Requires reading registered source files **past the cursor** (or with no cursor at all). This is the expensive part — see §6 reverse scan. Mark `source_scope = "unstaged"`.

---

## 6. Reverse-scan optimization (the efficiency ask)

**Core idea:** to find the N most recent messages we must **not** parse entire source histories. Read each source file **backward from its end**, collecting messages until we have enough recent ones, then stop.

### Per-source-kind strategy

| Source kind | Format | Reverse-scan approach |
|---|---|---|
| `pi`, `pig` | Append-ordered JSONL sessions | Byte-reverse scan from EOF |
| `codex` | JSONL under `~/.codex/sessions/…` | Byte-reverse scan from EOF |
| `claude-code` | JSONL under `~/.claude/projects/…` | Byte-reverse scan from EOF |
| `antigravity` | JSONL brain files | Byte-reverse scan from EOF |
| `deepseek-harness` | JSONL (optionally `.zstd`) | Byte-reverse scan (decompress tail) |
| `opencode` | SQLite DB | `SELECT … ORDER BY timestamp DESC LIMIT n` — native index scan |
| `cursor`, `copilot` | Experimental, JSONL | Reverse scan only when `experimental = true` |

### Cursor-aware reverse scan (avoid duplicating staged data)

`CursorState` (`crates/atrain-core/src/staging.rs`) records, per source file, `last_offset` (bytes fully parsed). The unstaged region of a file is `[cursor.last_offset, file_size)`. A reverse scan for `recent` starts at EOF and walks backward **only down to `cursor.last_offset`** — messages before that offset are already staged (tier 2) and must not be re-collected (would duplicate). Files with no cursor are scanned in full (bounded by the early-stop below).

### Early termination across sources

Maintain a **min-heap of size `n`** keyed by timestamp across all sources, holding the current best `n` candidates. While reverse-scanning a single file, once the next message's timestamp is older than the heap's minimum (and the heap already holds `n` candidates), stop scanning that file — everything further back in that file is older. This bounds per-file work to roughly "the n most recent messages in that file plus spill."

Then merge the per-source top-n into the global top-n, cap at `n`, and emit oldest → newest.

### Fallback

If byte-reverse scanning isn't implemented for a source kind yet, fall back to a bounded forward scan of the unstaged tail capped at `--limit` messages, still avoiding full-history parsing. Mark this as a TODO in the code; do not block the feature on it.

### What "scan" means here

Reusing the adapter/pipeline layer (`adapter.rs` `SourceAdapter`, `pipeline.rs`): enumerate session files for each registered source, then parse only the unstaged tail into message fields (`timestamp`, `role`, `text`, `session_id`, `message_id`) — **not** full canonical fragments. `recent` needs far less than a full `stage`: it does not need parts, media refs, or session-hash computation. This keeps the unstaged tier cheap.

---

## 7. Merge, dedup, ordering

1. Collect candidates from all three tiers.
2. Each candidate carries `source_scope` for tie-breaking/display.
3. Dedup by `message_id`: a message could theoretically appear in both staged and sealed (re-staged after sealing is rare but possible). Prefer `sealed` > `staged` > `unstaged` when ids collide.
4. Cap at `n` using the timestamp min-heap (ties broken by `session_id`, then `message_id`, for determinism).
5. Emit **oldest → newest** (reverse the selected top-n).

Filters (`--since`, `--until`, `--source`, `--session`) apply uniformly to all three tiers before merging.

---

## 8. Registration & scoping

Reuse `resolve_acting_committer(repo, author_hash)` (already in `commands.rs`): the committer must be registered and must have `[sources.<hash>.*]` configured; same warnings as `stage` about unregistered source stores found on disk. Only that committer's sources are scanned — consistent with the rest of atrain's per-committer source isolation.

---

## 9. Framework integration (the `--json` envelope tension)

Existing pattern: every command returns a `Value`; `emit()` in `main.rs` wraps it in the single-envelope `{ok, command, data, warnings, errors}`. In non-json mode `emit` does nothing (the command prints its own human lines to stdout); in json mode `emit` prints the envelope.

`--json` for `recent` must be **JSONL** (many lines), which conflicts with `emit`'s single-envelope line.

**Decision:** `recent` owns stdout directly (like `skill`/`tui` partially do):
- non-json: prints human lines to stdout; `emit` does nothing.
- `--json`: prints JSONL lines to stdout; **skip `emit`** for this command so no envelope line pollutes the JSONL stream.
- The command returns `Ok(json!({"shown": n}))` (or `Value::Null`); its dispatch arm does **not** call `emit`.
- Errors still flow through `run()`'s error branch, which emits the error envelope in json mode (stderr/stdout per existing behavior) — that's acceptable because an error means no JSONL was produced.

Document this as a deliberate, narrow exception: `recent` is a streaming message feed, so line-oriented output takes precedence over the single-envelope rule, consistent with `archive show --format jsonl` and canonical exports.

---

## 10. Errors & exit codes

- `0` success.
- `2` usage/config: not initialized (`atrain init` first), unregistered committer, invalid `--author-hash`, unparseable `--since`/`--until`.
- `1` runtime/IO: a source file failed to read/parse — scan continues, errors are counted and reported (warnings / stderr), not fatal, mirroring `stage` tolerances.

---

## 11. Files to create / modify (implementation roadmap, not code)

**Create:**
- `crates/atrain-core/src/recent.rs` — `RecentArgs`, `RecentMessage`, the three tier readers, reverse-scan logic, merge/dedup/cap, `run_recent(repo, args, json_mode) -> Result<Value>`, plus rendering helpers (human lines + JSONL lines). Unit tests for merge ordering, dedup, cap, and reverse-scan early-stop using in-memory fragments.

**Modify:**
- `crates/atrain-cli/src/main.rs`
  - Add `Command::Recent { limit, author_hash, source, since, until, session, no_tui }` — `--json`/`--repo` are global flags on `Cli`; add `--no-tui` with `conflicts_with = "json"` (global flag conflict via clap attribute).
  - Add `"recent"` to `command_name`.
  - Add dispatch arm: resolve repo + acting committer, gather `Vec<RecentMessage>`; then branch on mode — `--json` prints JSONL; else if `--no-tui` or non-TTY, print the full document; else run the TUI viewer. **Skip `emit`** in all branches (command owns stdout); return `Ok(())`.
- `crates/atrain-cli/src/commands.rs` — optional shared rendering helpers if reused elsewhere; otherwise keep rendering in `recent.rs`.
- `crates/atrain-cli/tests/cli.rs` (or a new test file) — integration tests: sealed-only recent, staged recent, unstaged recent (via synthetic/source fixtures), ordering oldest→newest, `--limit`, `--since`/`--until`, `--source`, `--session`, `--json` produces valid JSONL, dedup across tiers, reverse-scan early stop does not miss recent messages.

**Docs:**
- This file (`doc/recent-plan.md`).
- Optionally add `atrain recent` to the usage example list in `DEV.md`.

### TUI viewer files

- Reuse the existing `crates/atrain-cli/src/tui/` stack (ratatui/crossterm, `keys.rs`, `search.rs`). The recent viewer is a new small module (e.g. `tui/recent.rs` or a `recent_viewer` module) that renders the shared document and handles scroll/search keys; it is **not** part of the main TUI's view tree — a separate, simpler app entry (`run_recent_tui(document)`).
- If the shared document renderer is needed by both TUI and `--no-tui`, put it in `atrain-cli` (near `commands.rs`) or a small `doc_render` module so both paths call the same code.

---

## 12. Open questions / tradeoffs (to decide before coding)

1. **Search implementation in the TUI** — reuse `tui::search::SearchState` vs. a small local incremental-search over rendered lines. Prefer reuse if its API fits a plain document; otherwise mirror its behavior (incremental substring, `n`/`N` cycling).
2. **Thinking/tool markers** — plain ASCII markers (`thinking:`, `tool_call …`) preferred over emoji for log-friendliness; decide one convention and share it between TUI and `--no-tui` (same renderer).
3. **Reverse scan for compressed (`.zstd`) deepseek files** — decompress from the end is non-trivial; may require scanning the whole compressed file or skipping zstd until supported. Mark zstd reverse scan as fallback-to-forward-scan initially.
4. **Should `recent` auto-run `stage` first?** No — user explicitly wants unstaged included via a scan, but `recent` must remain read-only and not mutate cursors/fragments. The unstaged tier reads source tails directly without staging.
5. **TTY detection detail** — exact condition for auto-falling back from TUI to plain output (stdin+stdout both TTY, plus `TERM`/`NO_COLOR` heuristics already used by `atrain tui` if any). Reuse the existing TUI's guard.

---

## 13. Success criteria

- `atrain recent -n 20` opens a `less`-like TUI showing the 20 most recent messages oldest→newest, scrollable (↑/↓, PgUp/PgDn, g/G) with incremental `/` search and `n`/`N` hit cycling; full text/thinking/tool-call/tool-result content visible, nothing truncated.
- `atrain recent -n 20 --no-tui` prints the same document in full to stdout and exits (piping works).
- `atrain recent -n 20 --json` prints valid JSONL (20 objects), one per line, oldest→newest, each with complete parts.
- `--no-tui --json` together is a usage error (exit 2).
- Non-TTY stdout auto-falls back to `--no-tui` output with a stderr note.
- Unstaged messages appear without running `atrain stage` and without mutating `.atrain/staging` or cursors.
- Reverse scan bounds work: scanning a source file stops once the timestamp cutoff is passed; does not parse the full file history.
- Errors are non-fatal per-file; the command still returns what it could gather.
