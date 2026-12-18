# Session-scoped message identity plan

Status: design plan; implementation has not started.

## Goal

Treat a message's identity as the pair `(session_id, message_id)` throughout
the archive and its consumers. Keep `session_id` as the session identity and
retain the existing `message_id` value as the adapter-provided/canonical ID
within that session.

This allows different sessions to contain the same message ID without one
session's message replacing another's in the query database.

## Evidence and adapter fit

The current shards contain distinct sessions whose records reuse message IDs.
Their message records are present in the shard, but the native query database
stores `messages.id` as a global primary key and applies messages with
`INSERT OR REPLACE`. The later record therefore takes ownership of the ID;
the earlier session's message count falls to zero. Parts and link lookups also
use message IDs without consistently including their session.

The canonical `MessageRecord` and `PartRecord` already carry `session_id`.
The supported source families are pi, PiG, OpenCode, Codex, Antigravity,
Claude Code, and DeepSeek Harness. Their message records are all associated
with a session. Most current adapters derive message IDs using that session
ID. Codex currently derives sequence-based message IDs from its stable source
ID, which explains the observed cross-session collisions. A composite identity
handles both current and future adapter ID reuse without depending on each
source's ID uniqueness guarantees.

## Identity rules

1. A session remains identified by its existing `session_id`.
2. A message is identified only by `(session_id, message_id)`.
3. A part is identified by `(session_id, part_id)` and refers to its message
   by `(session_id, message_id)`.
4. Chunk, FTS, link, and viewer indexes must carry the same session scope when
   resolving a message or part.
5. Do not rewrite IDs in existing shard records. Shards remain immutable and
   old and new shards use the same record format.

The string `message_id` remains useful as a display or serialization field,
but it is no longer a standalone key. APIs that currently accept only a
message ID must either accept the session ID too or receive a precomputed
composite key.

## Changes by layer

### Canonical records and adapters

- Keep `MessageRecord.id`, `MessageRecord.session_id`, `PartRecord.id`,
  `PartRecord.message_id`, and `PartRecord.session_id` on the shard wire.
- Audit all seven adapters with a shared fixture/contract test that permits
  identical message IDs in different sessions and verifies that IDs are
  unchanged within one session across repeated parses.
- Do not make the Codex parser's existing message IDs globally unique as a
  prerequisite. Composite identity must safely read already sealed Codex
  shards and incrementally sealed snapshots. A later wire-ID cleanup can be
  considered separately if it preserves replay/deduplication across snapshots.

### Native query database and WASM projection

- Change the `messages` primary key to `(session_id, id)` and use the same
  conflict key for inserts/replacements.
- Change the `parts` primary key to `(session_id, id)`. Add or update indexes
  so part-to-message queries use `(session_id, message_id)`.
- Ensure chunk grouping and reassembly use session scope, including
  chunk-to-part/message resolution. `part_chunk` records already carry
  `session_id`; their archive wire representation does not need to change.
- Include `session_id` in primary/conflict keys for any other projected rows
  whose IDs are scoped by a message, including synthesized system-prompt
  parts. Keep FTS rows associated by `(session_id, part_id)`.
- Update session rollups so a session counts only its own composite-keyed
  messages and parts, including when a later shard adds a snapshot of the
  same session.
- Keep `project.rs` and the TypeScript/WASM projection behavior in parity;
  update schema and projection golden fixtures together.
- Bump the query schema version. The native query DB and browser OPFS DB are
  rebuildable caches, so discard/rebuild them from immutable shards rather
  than attempting to infer lost rows from the old globally keyed tables.

### Query, search, and viewer APIs

- Update message listing, detail, part, chunk, and search queries to join on
  both session ID and message ID. In particular, remove joins of the form
  `messages.id = parts.message_id` where session scope is available.
- Keep search hits' `session_id` and `message_id` together through result
  selection, result-to-message navigation, and pagination.
- Update TUI/viewer graph maps that currently key messages or mentions by
  `message_id` alone to key by the pair. Message IDs remain safe within a
  single-session view, but global cross-session maps must be composite.
- Keep the existing session-plus-message URL shape for message deep links;
  validate that loading a message uses both parameters.

### Commit links and generated link data

- Key link generation, lookup, deduplication, and SQLite caches by
  `(session_id, message_id)`.
- `messages.jsonl` already carries both fields; ensure readers and maps use
  both rather than `message_id` alone.
- Change `commits.jsonl` message references from bare message IDs to
  session-scoped references (for example `{session_id, message_id}`), or an
  equivalent explicitly versioned representation.
- Regenerate `atrain/links/*` from shards when the implementation lands.
  Preserve a clear compatibility path for older link files, or bump the link
  format version and rebuild them during upgrade.

## Compatibility and rollout

- The shard record schema does not change; existing archives remain readable.
- Rebuild native and browser query databases from shards after the schema
  version bump. The rebuild should restore messages currently hidden by ID
  replacement.
- Regenerate link files and any derived link databases from shards.
- Document that message IDs are scoped to a session; callers must not use a
  bare message ID as a cross-session key.
- This change does not merge distinct sessions that happen to share a title,
  nor does it change session identity or title derivation.

## Validation plan

- Add a minimal projection fixture with two sessions containing the same
  message ID and same part ID. Both messages and both parts must survive
  projection, listing, detail lookup, and search.
- Add a replay/incremental-shard fixture where the same session appears in
  successive shards. Reapplying the same `(session_id, message_id)` updates
  that logical message without duplicating it, while another session's same
  message ID remains distinct.
- Verify chunk retrieval, FTS result mapping, message deep links, commit-link
  lookups, and TUI/web session detail using colliding IDs.
- Verify that projection output from Rust and WASM/TypeScript remains equal.
- Rebuild the local archive query DB and confirm that the three affected
  Codex sessions recover their shard message counts and contents.
- Run adapter contract coverage for pi, PiG, OpenCode, Codex, Antigravity,
  Claude Code, and DeepSeek Harness.

## Implementation order

1. Add the collision fixtures and define composite key helpers/types at the
   query and projection boundaries.
2. Update native schema/projection plus query/detail/search functions; bump
   the schema version and rebuild the local query DB.
3. Mirror composite keys in WASM, TypeScript projection, browser schema, and
   viewer lookups; update parity fixtures.
4. Update link generation, link artifact format/readers, and regenerate links.
5. Update TUI/viewer callers and documentation, then run the validation plan.

