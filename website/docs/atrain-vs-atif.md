# Atrain vs ATIF

Atrain is an open-source tool that archives and searches local AI coding agent
session histories. It saves conversations from Claude Code, Codex CLI,
Antigravity, DeepSeek Harness, pi, and PiG into immutable, zstd-compressed
shards stored in Git (+ Git LFS), and projects them into a disposable local
SQLite index for browsing and full-text search — from a CLI, a terminal UI, or
a read-only web viewer. The archive format itself is defined by the
[Atrain Spec](atrain-spec.html).

ATIF (Agent Trajectory Interchange Format) is Harbor's standard for logging
and exchanging complete agent trajectories — see the
[official v2.0 specification](https://atif.harborframework.com/spec/v2.0). An
ATIF v2.0 document is newline-delimited JSON organized as `Session` →
`Trajectory` → `Step` → `ContentPart` / `Action`, built for debugging,
visualization, SFT, and RL pipelines where you want a clean, semantic
narrative of what an agent did.

## Why Atrain stores in the format of Atrain Spec instead of ATIF?

Atrain and ATIF have different jobs:

* **Atrain archives raw conversations.** The Atrain Spec is designed to preserve the complete, unedited record of every session — every message, every part, every tool call and result, every thinking block — exactly as it happened, with no loss. It is append-only, single-writer, and committed to Git (+ Git LFS) so the archive itself is durable and auditable.
* **ATIF builds trajectories.** ATIF v2.0 is an interchange format for *trajectories*: consolidated views of agent runs. It is built for debugging, visualization, SFT, and RL pipelines, where you want a clean, semantic narrative of what an agent did.

Because the goals differ, Atrain does not store ATIF natively. Atrain stores raw, source-faithful records in immutable zstd-compressed shards (see the [Atrain Spec](atrain-spec.html)). ATIF is a *derived* view: you can export any sealed Atrain session to ATIF with `atrain atif export`, but Atrain itself never writes ATIF as its source of truth.

## Atrain Spec vs ATIF: pros and cons

|  | Atrain Spec | ATIF v2.0 |
|---|---|---|
| **Primary goal** | Durable, append-only archive of raw agent conversations | Interchange format for agent trajectories (debugging, SFT, RL) |
| **Unit of storage** | Session → message → part, sealed into immutable shards | Session → Trajectory → Step → ContentPart / Action |
| **Timestamps** | UTC epoch milliseconds | RFC 3339 |
| **Canonical bytes** | Strict: UTF-8, sorted keys, no insignificant whitespace; hashes over canonical bytes | Not specified at wire level; NDJSON lines, integers as numbers |
| **IDs** | UUID v5 (session/source/message), UUID v4 (shard) | trajectory_id, session_id, event_id, action_id, step_id |
| **Lineage / branching** | Session-level fork only (`parent_session_id`, `root_session_id`); branching/rollback flattened into single time order via git commit ↔ conversation mentions | Native trajectory tree (`parent_trajectory_id`, `parent_reason`: subagent/fork/rewind/retry/candidate/compaction/continuation); Delta vs Self-Contained branch serialization |
| **Blobs / media** | `media_id = blake3(content)` → `media.index.jsonl` + `pack-NNNN.pack.zst` | `BlobReference` (`urn:sha256:<hex>`), optional `.atif.tar.zst` packaging |
| **Redaction** | Typed secret patterns → `«redacted:…»` markers at ingest | `modified_fields` with truncation (head/tail/head_tail) + redactions (omitted/masked/hashed) |
| **Branching / rollback** | Not supported natively — everything kept in time order | Native: rewinds, retries, candidates, continuations as sibling trajectories |
| **Best for** | Long-term archival, audit, rebuildable query index, Git-backed durability | Cross-tool interchange, training data, consolidated agent narratives |

**In short:** Atrain is the *source of truth* — everything happened exactly once, in order, and is never rewritten. ATIF is a *derived interchange format* — consolidated, possibly branched, optimized for consumption by training and analysis pipelines.

## Atrain is open

The Atrain archive format is open and fully specified in the [Atrain Spec](atrain-spec.html). Anyone can write a parser to read Atrain shards without depending on the Atrain CLI, TUI, or web viewer. From those records you can:

* **Convert to ATIF** — `atrain atif export` already provides this feature (`atrain atif export [session-prefix] --out file.atif.jsonl`).
* **Build your own analyzer** — read the canonical JSONL records directly and write whatever aggregations, visualizations, or training exporters you need.

The archive is append-only, single-writer, and committed to Git, so it is stable enough to build tooling against.

## Export Atrain archive → ATIF

Atrain supports exporting sealed archive sessions to ATIF v2.0 (read-only — the archive itself is never modified):

```sh
atrain atif export <session-prefix> --out session.atif.jsonl
atrain atif export --out archive.atif.jsonl --source pig --since <epoch-ms> --until <epoch-ms>
```

## Import ATIF → Atrain

Importing ATIF into Atrain is not yet supported. The reason is information loss: ATIF's consolidated trajectories aggregate and fold events (tool-call results merged back into actions, steps condensed, branches serialized as Delta or Self-Contained). Some Atrain details cannot be reliably recovered from an aggregated ATIF journey, such as:

* The exact raw byte layout and chunk boundaries of oversized parts (`part_chunk` runs)
* The original canonical JSONL byte ordering and hash chain
* The full shard/media pack addressing (`media_id` → pack offset/length)

If you need ATIF → Atrain, file an issue describing your use case so we can design the round-trip carefully.

## Branching and rollback: flattened into one time order

ATIF models branching natively: a trajectory can have a `parent_trajectory_id` with a `parent_reason` (`subagent`, `fork`, `rewind`, `retry`, `candidate`, `compaction`, `continuation`), serialized either as a Delta branch (omitting the shared prefix) or a Self-Contained branch (copying the prefix).

Atrain deliberately does **not** model branching or rollback in the archive format. Instead:

* **Every conversation turn is preserved** in the order it happened — including abandoned tool calls, rolled-back edits, and retried generations. Nothing is deleted or hidden.
* **Branching and rollback are flattened** into a single, time-ordered archive. The relationship between a commit and the conversation that produced it is captured through `links/commits.jsonl` and `links/messages.jsonl` (commit SHA ↔ message mentions), so you can still trace "what conversation made this commit" without a native branch graph.

This keeps Atrain simple, append-only, and easy to reason about: read the shards in order, and you see the complete, unedited history. If you need ATIF's branching model for analysis, export with `atrain atif export` — the ATIF consolidator can reconstruct branches from the raw Atrain events.

---

**See also:** [Atrain Spec](atrain-spec.html) · [CLI reference — `atrain atif`](cli-reference.html)