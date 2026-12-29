# ATIF v2.0 vs atrain sealed format: research comparison

Status: research only — no implementation planned or implied.
Source: https://github.com/harbor-framework/harbor/blob/main/rfcs/0001-trajectory-format.md (ATIF v1.0–v1.8) and https://atif.harborframework.com/spec/v2.0/index.md (ATIF v2.0 "Final", released 2026-12-18, RFC 0004 / PR #4134).
Target: atrain sealed archive format as defined in `website/docs/atrain-spec.md`.

## Scope

Compare ATIF v2.0 (the current interchange-format specification from the Harbor project) with atrain's own sealed archive format. Note structural differences, intentional design divergences, and any surface that would matter if atrain ever consumed or emitted ATIF. No code changes.

## ATIF v2.0 in brief

ATIF (Agent Trajectory Interchange Format) is Harbor's standardized NDJSON specification for logging complete agent runs across evaluation, observability, debugging, SFT, and RL workflows. It defines **two document types on one wire**:

- **`events`** (`.atif-e.jsonl`) — append-only stream emitted 1:1 as native harness events occur *while an agent runs*. Derived fields (`step_id`, `final_metrics`, union `type` discriminators) are **omitted** until consolidation.
- **`trajectories`** (`.atif.jsonl`, or `.atif.tar.zst` portable archive) — consolidated multi-trajectory document produced by a deterministic **Stream Consolidation Algorithm** (3 phases: DAG linearization → turn-state-machine folding → derived fields/truncation/emission). Holds one or more linear trajectories (roots, subagents, forks, candidates, rewinds, compactions, continuations) with an optional line-1 `meta.manifest` directory preview.

**Core data model:** `Session` → `Trajectory` (1..N per session) → `Step` (user/system/agent turn) → `ContentPart[]` (text/reasoning/data/image/audio/video/document/action) + `Action[]` (tool/system/user_interaction/policy/internal, with optional `canonical` overlay from a 28-variant Canonical Actions Catalog).

**Lineage:** every trajectory carries `parent_trajectory_id`, `parent_reason` (subagent/fork/rewind/retry/candidate/compaction/continuation/other/string), `ancestor_trajectory_ids`, `child_trajectory_ids`, `trajectory_depth`. Two branching serialization modes: **Delta** (omit unchanged shared prefix, `parent_steps_excluded: true`) and **Self-Contained** (copy prefix, stamp `original_trajectory_id`).

**Metrics:** inclusive token accounting invariant (`input_tokens >= cache_read + cache_write`, `output_tokens >= reasoning_tokens`), per-provider normalization table (Anthropic/OpenAI/Gemini/OpenCode/OpenHands), `StepMetrics` + `FinalMetrics` with all-or-nothing cost rollup (`cost_source` reported/estimated), `granular` per-model/modality breakdown, `prompt_token_ids`/`completion_token_ids`/`logprobs` for RL.

**Blobs & packaging:** content-addressed `BlobReference` (`urn:sha256:<hex>`, optional `uri`, `media_type`, `size_bytes`); optional `.atif.tar.zst` (ustar/pax + zstd, `atif.jsonl` first entry, blobs at `blobs/sha256/<xx>/<hex>`).

**Extensions:** namespaced `extensions` map (reverse-DNS or URI) on every record payload; standalone `ExtensionRecord` lines; standardized `"com.harborframework.v1"` namespace for v1.x round-trip.

**Timestamps:** RFC 3339 strings (`"2026-10-30T18:00:00Z"`, any offset accepted). Integers as JSON numbers, never protojson-quoted strings. Readers lenient by default; unknown fields/types skipped.

## atrain sealed format in brief

Single normative format defined in `website/docs/atrain-spec.md` (plus `doc/recent-plan.md` for `atrain recent` read-only cross-tier semantics).

**Layout:** `<archive_root>/atrain/` with `atrain.toml` manifest, `atrain.index.jsonl` (shard catalog), `atrain.sessions.jsonl` (session catalog), `annotations.jsonl`, `links/` (`commits.jsonl`, `messages.jsonl` — git cross-refs), `media/` (`media.index.jsonl` + `pack-NNNN.pack.zst`), `shards/<committer-hash>/<YYYY>/<MM>/<shard_id>.jsonl.zst` (Git LFS).

**Record model (shard stream, canonical JSONL):** `shard_header` → per session, in seal order: `session` record then `message` records ordered by `seq`, each followed by `part` records ordered by `seq` (oversized → `part_chunk` runs), `session_event` records interleaved by `seq`, then `shard_footer`. Record types: `shard_header`, `session`, `message`, `part`, `part_chunk`, `session_event`, `shard_footer`. All `v = 1`.

**Timestamps:** UTC epoch **milliseconds** (i64). Fractions (cost) as decimal strings, never floats. IDs: UUID v5 (atrain-generated sessions/sources/messages), UUID v4 (shards, annotation ids).

**Canonical bytes:** UTF-8 no BOM, object keys sorted lexicographically (RFC 8785 JCS as reference), no insignificant whitespace, exactly one `\n` per object including last.

**Integrity:** blake3 over canonical bytes excluding footer (`logical_sha256`, also in footer+index) and blake3 over compressed file bytes (`file_sha256`); reader verifies both, rejects mismatches.

**Immutability:** shards immutable once sealed; corrections produce new sessions; optional compaction copies records unchanged into replacement shards preserving session ID + logical hash.

**Sources/kinds:** pi/pig/opencode/codex/antigravity/claude/deepseek, per registered committer (`[[authors]]` block, `hash = blake3(name|email)[:8]`).

**Redaction:** secrets redacted at ingest (`privacy.redact = true`), redaction-aware archive.

**Derived state (non-normative):** `.atrain/` — staging, cursors, query.db — rebuildable with `atrain cache rebuild`; never committed. The query DB is a denormalized projection, never source of truth.

## Dimension-by-dimension comparison

| Dimension | ATIF v2.0 | atrain sealed |
|---|---|---|
| Purpose / stance | Interchange format: unified logging for debugging, visualization, SFT, RL; cross-harness | Archive format: durable, queryable, append-only archive; ingest-from-harness then seal/commit |
| Document modes | Dual: `events` (live stream) + `trajectories` (consolidated multi-trajectory doc) | Single: shard stream (session-linear, sealed) |
| Serialization | NDJSON, one `AtifRecord` envelope per line, discriminated by `type` (meta/event/session/trajectory/step/extension) | Canonical JSONL, one record per line, tagged by `type` (shard_header/session/message/part/part_chunk/session_event/shard_footer) |
| Byte canonicalization | Not specified at wire level (integers as numbers, omitted ≠ null); protobuf/JSON-Schema co-projections exist | Strict: UTF-8 no BOM, sorted keys, no insignificant whitespace, trailing `\n`; hashes computed over canonical bytes |
| Timestamps | RFC 3339 (`2026-10-30T18:00:00Z`, any offset accepted) | UTC epoch **milliseconds** (i64) |
| IDs | `trajectory_id`, `session_id`, `event_id`, `action_id`, `step_id` (1-based ordinal); no UUID mandate | UUID v5 (session/source/message), UUID v4 (shard/annotation) |
| Unit of history | Trajectory (linear execution path) within a lineage tree | Session within shard stream; one shard holds many sessions |
| Lineage / branching | Native: `parent_trajectory_id`, `parent_reason` (subagent/fork/rewind/retry/candidate/compaction/continuation/other), `ancestor_trajectory_ids`, `child_trajectory_ids`, `trajectory_depth`; Delta vs Self-Contained branch serialization | Session-level fork only: `parent_session_id`, `root_session_id`; no trajectory-branching model in sealed format |
| Step granularity | One logical turn per step; multi-LLM-call via `llm_call_count` (v1.7 carryover) + per-step metrics; content + actions interleaved in generation order | `message` (seq within session) → `part` (seq within message); linear, no branching |
| Actions / tools | `Action[]` per step: `action_id`, name, arguments, output, `canonical` overlay (28 semantic variants: shell_command, file_read, subagent, search, …), `executor` plane (client/environment/provider/external), approvals, `task_id` for background, environment targeting, nested `parent_action_id` | `part` kind `tool_call`/`tool_result`: `tool_call_id` correlation, `tool_name`, `arguments`, `is_error`, `duration_ms`; raw harness form preserved, no semantic overlay |
| Content model | `ContentPart`: text/reasoning (text/summarized/signature)/data/image/audio/video/document/action; citations | `part` kind text/thinking/tool_call/tool_result/image/other; `text`, `media_id` (into media index), `tool_call_id`, `tool_name` |
| Reasoning | First-class `reasoning` ContentPart with `text`/`summarized`/`signature`; provider-redacted handled | `thinking` part kind |
| Multimodal | image/audio/video/document via `MediaSource` (blob ref + `duration_sec` for audio/video); images in `images/` subdir convention | `image` part kind → `media_id` into `media.index.jsonl` + pack blobs; separate files, never inline |
| Metrics / tokens | Inclusive token accounting invariant; per-provider normalization (Anthropic/OpenAI/Gemini/OpenCode/OpenHands); `StepMetrics` + `FinalMetrics` with cost rollup; `prompt_token_ids`/`completion_token_ids`/`logprobs` for RL | `Usage` object (input/output/cache_read/cache_write/reasoning/total, nullable u64) on `session` and `message`; `cost` decimal string; implementations MUST NOT derive unreported values |
| Cost | `cost_usd` per step/action + `total_cost_usd` rollup (all-or-nothing); `cost_source` (reported/estimated) | `cost` decimal-string USD per session/turn |
| Compaction / context | `compaction: CompactionInfo` on Step: trigger/boundary (replace/truncate/append), event_id range, summary, tokens_before/after, `compaction_trajectory_id`; normative context-boundary rule | `session_event` with open-vocabulary `event_type` including `context_edit`, compaction; no structured compaction-boundary semantics |
| Subagents | `SubagentDefinition` catalog, `SubagentTrajectoryRef` (trajectory_id / trajectory_path), embedded `subagent_trajectories` array; lineage `parent_reason: "subagent"` | Not in sealed record model; sources are per-committer |
| VCS / repo | `EnvironmentDefinition.vcs` (git/jj/hg/perforce/other, repo_uri, branch, commit, dirty, diff blob ref) | `links/commits.jsonl` + `links/messages.jsonl` map archive text → git commit shas; manifest `[git]` table |
| Integrity / hashing | Content-addressed blobs via `urn:sha256:<hex>`; `.atif.tar.zst` packaging | blake3 `logical_sha256` (canonical bytes excl. footer) + `file_sha256` (compressed bytes); reader verifies both |
| Compression / packaging | Optional `.atif.tar.zst` (ustar/pax + zstd, `atif.jsonl` first entry) | Every shard is a single zstd frame over canonical JSONL; Git LFS for shards/media packs |
| Extensions | Namespaced `extensions` map on every record payload; standalone `ExtensionRecord` lines; `"com.harborframework.v1"` round-trip namespace | Opaque `metadata` object on most records; unknown fields preserved verbatim on round-trip |
| Redaction / truncation | `modified_fields` (truncation: head/tail/head_tail + blob offload; redactions: omitted/masked/hashed + reason+code+count); redaction before blob offload; 16 KiB inline default threshold | `privacy.redact`, `privacy.extra_patterns`; typed secret patterns → `«redacted:…»` markers at ingest |
| Append-only / immutability | `events` stream append-only; `trajectories` consolidated output; lineage preserved | Shards immutable once sealed; corrections = new sessions; catalogs append on seal |
| Cross-refs / links | `event_id`/`action_id`/`step_id` anchoring; session/trajectory/step records reference each other | `links/commits.jsonl`, `links/messages.jsonl` (commit→message, message→commit mentions); session catalog → shard |
| Reader stance | Lenient by default (skip unknown types/fields, support 16 MiB lines, tolerate crash-trailing line, accept `ATIF-v2.x` minors) | Tolerates unsorted keys/stray whitespace on read; writers must emit canonical bytes |
| Local state vs archive | Not specified (single document) | `.atrain/` (staging, cursors, query.db) non-normative, rebuildable, never committed |

## Key differences highlighted

### A. Dual-stream vs single sealed stream

ATIF separates *live emission* (`events`, derived fields omitted) from *consolidated interchange* (`trajectories`, full lineage + derived metrics) via a deterministic 3-phase consolidation algorithm. Atrain has **one** canonical sealed shard stream: ingestion normalizes harness sources into `session`/`message`/`part` records at seal time; there is no separate "live stream → consolidated doc" pipeline in the sealed format itself.

Branching/lineage (subagents, rewinds, Best-of-N candidates, compaction runs) is native and first-class in ATIF v2.0. Atrain only models session-level forks (`parent_session_id`/`root_session_id`); there is no trajectory-branching or consolidation model in the sealed format.

### B. Timestamps: RFC 3339 vs epoch-ms

ATIF uses RFC 3339 strings; atrain uses UTC epoch-millisecond i64 integers everywhere. This is a direct serialization incompatibility for any mapping.

### C. Canonical actions overlay

ATIF adds `Action.canonical` — a harness-agnostic semantic overlay (28 variants: `shell_command`, `file_read`, `search`, `subagent`, `multi`, …) preserving the raw `Action.name`/`arguments`/`output`. Atrain's `part` kinds carry raw `tool_name`/`arguments` with `tool_call_id` correlation but no canonical action taxonomy.

### D. Content-addressed blobs

Both keep binaries out of the record stream, but differently: ATIF uses `BlobReference` (`urn:sha256:<hex>`, optional `uri`, `media_type`, `size_bytes`) packaged per-document in `.atif.tar.zst`; atrain uses `media_id = blake3(content)` into `media.index.jsonl` + `pack-NNNN.pack.zst` addressed by offset/length into the decompressed pack stream, with Git LFS. ATIF's blob scheme is document-relative; atrain's is archive-global.

### E. Lineage & branching

ATIF v2.0 has a full trajectory tree (parent/child, depth, ancestor ids, Delta vs Self-Contained branch serialization, `original_trajectory_id` provenance on copied steps). Atrain's sealed format is session-linear within shards; session forks exist but there is no trajectory-branching or consolidation model.

### F. Metrics accounting

ATIF enforces an **inclusive token accounting invariant** (`input_tokens >= cache_read + cache_write`, `output_tokens >= reasoning_tokens`) with per-provider normalization formulas and all-or-nothing cost rollup, `cost_source`, `granular` per-model breakdown, token IDs + logprobs for RL. Atrain's `Usage` object is nullable u64 fields with a "MUST NOT derive unreported values" rule and decimal-string cost — simpler, no invariant enforcement.

### G. Extensions vs opaque metadata

ATIF: namespaced `extensions` (reverse-DNS/URI) on every record + standalone `ExtensionRecord` lines + standardized `"com.harborframework.v1"` round-trip namespace. Atrain: opaque `metadata` object on most records; unknown JSON fields preserved verbatim for forward compatibility.

### H. Reader contract

ATIF v2.0 specifies lenient reading (skip unknown types/fields, 16 MiB line floor, tolerate partial trailing line, accept `ATIF-v2.x` minors). Atrain specifies tolerant reading (unsorted keys/stray whitespace) but strict canonical writing.

## Possible mapping observations (context only)

If atrain were ever to consume or emit ATIF:

- `atrain session` ↔ ATIF `Trajectory` (root) or `Session`; `message` ↔ `Step`; `part` ↔ `ContentPart` (plus `Action` for tool_call/tool_result pairs).
- Epoch-ms ↔ RFC 3339 conversion needed in both directions.
- atrain `tool_call_id` correlation maps to ATIF `action_id`/`source_call_id`; canonical action taxonomy would be additive.
- atrain shard hashes are blake3 vs ATIF `urn:sha256` digest — different algorithms, not interchangeable without re-hashing.
- atrain session-level fork (`parent_session_id`) could map to ATIF `parent_reason: "fork"` lineage, but atrain has no Delta/Self-Contained branching serialization.
- atrain `session_event` compaction could map to ATIF `Step` with `compaction: CompactionInfo`, but atrain lacks the structured boundary/trigger semantics.
- atrain `.atrain/` local state (staging/cursors/query.db) has no ATIF analogue; ATIF's `.atif-e.jsonl` live stream has no atrain sealed-format analogue.

No code was written or proposed in this research.
