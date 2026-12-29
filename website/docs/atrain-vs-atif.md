# atrain vs ATIF

> **atrain** — Agentic Trajectory Information: a durable, queryable archive of local agent session histories.
> **ATIF** — Agentic Trajectory Interchange Format (v2.0): a standardized NDJSON format for logging and exchanging complete agent trajectories.

This page explains why atrain stores data in its own archive format (the [atrain spec](atrain-spec.html)) rather than in ATIF, how the two compare, and how they relate through the `atrain atif export` command.

## Why atrain uses its own spec instead of ATIF

atrain and ATIF have different jobs:

* **atrain archives raw conversations.** The atrain spec is designed to preserve the complete, unedited record of every session — every message, every part, every tool call and result, every thinking block — exactly as it happened, with no loss. It is append-only, single-writer, and committed to Git (+ Git LFS) so the archive itself is durable and auditable.
* **ATIF builds trajectories.** ATIF v2.0 is an interchange format for *trajectories*: consolidated, consolidated views of agent runs organized as `Session` → `Trajectory` → `Step` → `ContentPart` / `Action`. It is built for debugging, visualization, SFT, and RL pipelines, where you want a clean, semantic narrative of what an agent did.

Because the goals differ, atrain does not store ATIF natively. atrain stores raw, source-faithful records in immutable zstd-compressed shards (see the [atrain spec](atrain-spec.html)). ATIF is a *derived* view: you can export any sealed atrain session to ATIF with `atrain atif export`, but atrain itself never writes ATIF as its source of truth.

## atrain spec vs ATIF: pros and cons

| | atrain spec | ATIF v2.0 |
|---|---|---|
| **Primary goal** | Durable, append-only archive of raw agent conversations | Interchange format for agent trajectories (debugging, SFT, RL) |
| **Unit of storage** | Session → message → part, sealed into immutable shards | Session → Trajectory → Step → ContentPart / Action |
| **Timestamps** | UTC epoch milliseconds | RFC 3339 |
| **Canonical bytes** | Strict: UTF-8, sorted keys, no insignificant whitespace, hashes computed over canonical bytes | Not specified at wire level; NDJSON lines, integers as numbers |
| **IDs** | UUID v5 (session/source/message), UUID v4 (shard) | trajectory_id, session_id, event_id, action_id, step_id |
| **Lineage / branching** | Session-level fork only (`parent_session_id`, `root_session_id`); branching/rollback flattened into single time order via git commit ↔ conversation mentions | Native trajectory tree: `parent_trajectory_id`, `parent_reason` (subagent/fork/rewind/retry/candidate/compaction/continuation), Delta vs Self-Contained branch serialization |
| **Blobs / media** | `media_id = blake3(content)` → `media.index.jsonl` + `pack-NNNN.pack.zst` | `BlobReference` (`urn:sha256:<hex>`), optional `.atif.tar.zst` packaging |
| **Redaction** | Typed secret patterns → `«redacted:…»` markers at ingest | `modified_fields` with truncation (head/tail/head_tail) + redactions (omitted/masked/hashed) |
| **Branching / rollback** | Not supported natively — everything is kept in time order | Native: rewinds, retries, candidates, continuations as sibling trajectories |
| **Best for** | Long-term archival, audit, rebuildable query index, Git-backed durability | Cross-tool interchange, training data, consolidated agent narratives |

**In short:** atrain is the *source of truth* — everything happened exactly once, in order, and is never rewritten. ATIF is a *derived interchange format* — consolidated, possibly branched, optimized for consumption by training and analysis pipelines.

## atrain is open

The atrain archive format is open and fully specified in the [atrain spec](atrain-spec.html). Anyone can write a parser to read atrain shards without depending on the atrain CLI, TUI, or web viewer. From those records you can:

* **Convert to ATIF** — `atrain atif export` already provides this feature (`atrain atif export [session-prefix] --out file.atif.jsonl`).
* **Build your own analyzer** — read the canonical JSONL records directly and write whatever aggregations, visualizations, or training exporters you need.

The archive is append-only, single-writer, and committed to Git, so it is stable enough to build tooling against.

## Export direction: atrain → ATIF supported; ATIF → atrain not yet

atrain supports exporting to ATIF v2.0:

```sh
atrain atif export <session-prefix> --out session.atif.jsonl
atrain atif export --out archive.atif.jsonl --source pig --since <epoch-ms> --until <epoch-ms>
```

The reverse — **ATIF → atrain import** — is not yet supported. The reason is information loss: ATIF's consolidated trajectories aggregate and fold events (tool-call results merged back into actions, steps condensed, branches serialized as Delta or Self-Contained). Some atrain details cannot be reliably recovered from an aggregated ATIF journey, such as:

* The exact raw byte layout and chunk boundaries of oversized parts (`part_chunk` runs)
* The original canonical JSONL byte ordering and hash chain
* The full shard/media pack addressing (`media_id` → pack offset/length)

If you need ATIF → atrain, file an issue describing your use case so we can design the round-trip carefully.

## Branching and rollback: flattened into one time order

ATIF models branching natively: a trajectory can have a `parent_trajectory_id` with a `parent_reason` (`subagent`, `fork`, `rewind`, `retry`, `candidate`, `compaction`, `continuation`), serialized either as a Delta branch (omitting the shared prefix) or a Self-Contained branch (copying the prefix).

atrain deliberately does **not** model branching or rollback in the archive format. Instead:

* **Every conversation turn is preserved** in the order it happened — including abandoned tool calls, rolled-back edits, and retried generations. Nothing is deleted or hidden.
* **Branching and rollback are flattened** into a single, time-ordered archive. The relationship between a commit and the conversation that produced it is captured through `links/commits.jsonl` and `links/messages.jsonl` (commit SHA ↔ message mentions), so you can still trace "what conversation made this commit" without a native branch graph.

This keeps atrain simple, append-only, and easy to reason about: read the shards in order, and you see the complete, unedited history. If you need ATIF's branching model for analysis, export with `atrain atif export` — the ATIF consolidator can reconstruct branches from the raw atrain events.

---

**See also:** [atrain spec](atrain-spec.html) · [CLI reference — `atrain atif`](cli-reference.html) · [CLI reference — `atrain recent`](cli-reference.html)
