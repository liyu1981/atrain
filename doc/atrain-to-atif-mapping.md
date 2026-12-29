# atrain → ATIF v2.0 mapping methods

Status: research only — no implementation planned or implied.
Scope: methods for mapping the atrain sealed archive format (`website/docs/atrain-spec.md`) into ATIF v2.0 (`https://atif.harborframework.com/spec/v2.0/index.md`, Final 2026-12-18). Direction is **atrain → ATIF** (atrain as producer / exporter). No code.

## 1. Assumptions and framing

- atrain produces sealed shards: immutable zstd frames over canonical JSONL record streams (`shard_header` → `session` → `message`/`part`/`part_chunk`/`session_event` → `shard_footer`), grouped under `shards/<committer-hash>/<YYYY>/<MM>/<shard_id>.jsonl.zst`, with catalogs (`atrain.index.jsonl`, `atrain.sessions.jsonl`), manifest (`atrain.toml`), media packs, and links (`links/commits.jsonl`, `links/messages.jsonl`).
- ATIF v2.0 has two document modes: **`events`** (`.atif-e.jsonl`, append-only live stream, derived fields omitted) and **trajectories** (`.atif.jsonl` / `.atif.tar.zst`, consolidated multi-trajectory document with full lineage and derived metrics). Since atrain's sealed archive is already a *consolidated, post-ingestion artifact* and has no separate live event stream, the natural atrain → ATIF mapping targets the **`trajectories` document** directly. An `events` document could be derived as a secondary, lossier view but is not the primary mapping target.
- atrain's sealed format is session-linear (one shard stream, sessions in seal order, messages ordered by `seq` within a session). ATIF `trajectories` supports a lineage tree (root/subagent/fork/rewind/retry/candidate/compaction/continuation) with Delta vs Self-Contained branch serialization. atrain has no trajectory-level branching in the sealed format, so mapping produces **root trajectories only** (one per atrain session) with no parent links, unless lineage is heuristically reconstructed from session catalog fields (`parent_session_id`/`root_session_id`).
- Mapping is **format conversion**, not record editing: atrain shards remain the source of truth; the ATIF document is a derived interchange artifact.

## 2. High-level mapping strategies

Two distinct methods are possible, trading fidelity for simplicity:

### Method A — Session-as-root-trajectory (recommended, direct)
Each atrain `session` record becomes one ATIF `Trajectory` record (root, `trajectory_depth: 0`, `ancestor_trajectory_ids: []`, no `parent_trajectory_id`). Each atrain `message` becomes one ATIF `Step`. Each atrain `part` becomes one or more ATIF `ContentPart`s; `tool_call`/`tool_result` pairs become `Action`s with optional `canonical` overlay.

- Atrain session-level fork fields (`parent_session_id`, `root_session_id`) are not mapped into ATIF lineage (no equivalent session→session parent link in ATIF `Trajectory`); they survive only if carried in `Trajectory.extensions` or `Session.tags`.
- Produces a flat set of root trajectories; no Delta/Self-Contained branching decisions are needed.
- Highest structural fidelity to atrain's session-linear model.

### Method B — Consolidation-simulation (experimental)
Treat each atrain shard as a synthetic "events stream" and run an ATIF-style consolidation pass to derive trajectories, steps, and actions, potentially splitting long sessions into multiple trajectories or grouping by committer/source kind.

- Lower fidelity: atrain shards already encode the final consolidated form; re-consolidating risks inventing boundaries that atrain does not track.
- Only justified if the consumer needs ATIF-native lineage (e.g., to attach synthetic subagent or rewind branches). Not recommended for a direct export.

### Packaging method
- **Plain `.atif.jsonl`**: line 1 `meta` (`document_type: "trajectories"`), then `session` (optional), `trajectory` + ascending `step` records, pass-through `extension` records. Simplest; no blob archive.
- **`.atif.tar.zst`**: ustar/pax + zstd, `atif.jsonl` first entry, offloaded blobs at `blobs/sha256/<xx>/<hex>`. Required only if atrain media blobs are offloaded out of the NDJSON body via `BlobReference`. Adds packaging complexity; atrain already stores media in packs (`media.index.jsonl` + `pack-NNNN.pack.zst`), so a direct pack→tar.zst blob migration is possible but lossy re: atrain's offset/length addressing.

## 3. Record-type mapping

| atrain record | ATIF target | Notes |
|---|---|---|
| `shard_header` | `meta` + first `trajectory` | `shard_id` → not natively carried; could go in `Trajectory.modified_fields` or `extensions`. Seal time → `create_time`. |
| `session` | `SessionRecord` (optional `meta.manifest` preview) + `TrajectoryRecord.trajectory` | Core entity. `session.id` → `session_id` / `trajectory_id` (or a derived `trajectory_id` if decoupled). |
| `message` | `StepRecord.step` | `message.seq` → `step.step_id`; `message.role` → `step.source`; `message.timestamp` → `step.start_time`/`end_time`; `message.stop_reason` → `step.stop_reason`; `message.tokens`/`message.cost` → `step.metrics`; `message.metadata` → `step.modified_fields` or `extensions`. |
| `part` (text/thinking/other) | `Step.content` `ContentPart` (type text/reasoning/other) | `part.kind` → `ContentPart.type` (text/thinking→reasoning?/other); `part.text` → `ContentPart.text`; `part.metadata` → `ContentPart.modified_fields`/`extensions`. |
| `part` (tool_call) | `Step.actions` `Action` (+ `ContentPart {type:"action", action_id}` marker in `content`) | `part.tool_call_id` → `Action.action_id`; `part.tool_name` → `Action.name`; `part.arguments` → `Action.arguments`; optional `canonical` overlay derived from `tool_name`. |
| `part` (tool_result) | `Action.output` + `Action.canonical` (e.g. shell_command exit_code) | `part.tool_call_id` → matched to `Action.action_id`; `part.text` → `Action.output` parts; `part.is_error` → `Action.errored` + `Action.error`; `part.duration_ms` → `Action.metrics.duration_ms` / `Action.end_time - start_time`. |
| `part` (image) | `ContentPart` (type image, `source: MediaSource`) | `part.media_id` → `BlobReference.digest` (`urn:sha256:…`) resolved through atrain `media.index.jsonl` → `.atif.tar.zst` blob entry or kept inline base64 (not recommended). |
| `part_chunk` | Reassembled into parent part before mapping | Chunks must be reassembled (`chunk_index`/`offset`) into a single `ContentPart`/`Action.output` before emitting ATIF; ATIF has no chunking concept for ContentParts (uses `modified_fields.truncation` + `BlobReference` for oversized fields instead). |
| `session_event` | `Step` (source system, `compaction` CompactionInfo when applicable) or `Step.extensions` | `session_event.event_type` open vocabulary; `context_edit`/compaction → `Step.compaction` with `trigger`/`boundary`/`summary`; `session_event.timestamp` → step timestamps; `session_event.data` → `Step.modified_fields`/`extensions`. |
| `shard_footer` | `Trajectory.final_metrics` + `Trajectory.status` derivation | `shard_footer.record_count`/`session_count` inform rollup; footer hashes (`logical_sha256`, `file_sha256`) → `Trajectory.modified_fields` or `extensions` (provenance), not part of ATIF's own integrity model (ATIF uses `urn:sha256` on blobs only). |
| `atrain.index.jsonl` | `meta.manifest` (`trajectories` preview) | Per-shard entries → optional manifest `trajectories[]` entries (summary fields only; per spec MUST NOT inline large catalogs). |
| `atrain.sessions.jsonl` | `SessionRecord` lines | Session catalog → optional `session` records preceding their trajectories. |
| `annotations.jsonl` | `extension` records (`ExtensionRecord`) | `kind: tag/note` → `ExtensionPayload.namespace` e.g. `"com.atrain.annotation"`; `value` → `data`. |
| `links/commits.jsonl`, `links/messages.jsonl` | `extension` records or `Trajectory.modified_fields` | Git cross-references → namespaced extension `"com.atrain.links"`; alternatively dropped (ATIF has no git-link concept). |
| `atrain.toml` manifest | `meta.extensions` or dropped | Manifest is atrain-specific; not part of ATIF. Could survive as `extensions["com.atrain.manifest"]` for round-trip. |

## 4. Field-level mapping methods

### 4.1 ID mapping
| atrain | ATIF | Method |
|---|---|---|
| `session.id` (UUID v5) | `session_id` + `trajectory_id` | `session_id` = `session.id`; `trajectory_id = "atrain:<session.id>"` (decided). Both unique within the file; UUID v5 satisfies uniqueness. |
| `message.id` (UUID v5) | `step.step_id` + `step.event_ids[]` | `step_id` = `message.seq` (1-based ordinal within trajectory). `event_ids` = synthesized `event_id`s (e.g., `"evt:<session.id>:<message.seq>"`); ATIF requires `event_id` unique within `trajectory_id`. |
| `part.id` | `Action.action_id` (tool parts) / not carried (content parts) | `tool_call_id` → `action_id`; must be unique within `trajectory_id`. Non-tool parts have no ATIF id; they are anonymous `ContentPart`s. |
| `shard_id` (UUID v4) | not natively carried | Preserve via `Trajectory.modified_fields["shard_id"]` or `extensions["com.atrain.shard_id"]` if round-trip fidelity is needed. |
| `external_id` (harness-side) | not directly carried | Could go in `Step.extensions` or `Action.extensions` namespaced `"com.atrain.external_id"`. |

### 4.2 Timestamp mapping
| atrain | ATIF | Method |
|---|---|---|
| epoch ms (i64, UTC) | RFC 3339 string (`2026-10-30T18:00:00Z`) | Convert `message.timestamp`, `session.started_at`/`ended_at`, `part.duration_ms`-adjacent fields, `shard_header.created_at`, `shard_footer.created_at` to RFC 3339 UTC with trailing `Z`. ATIF readers accept any RFC 3339 offset; emit `Z` for determinism. |
| `part.duration_ms` / `message.duration_ms` | `Action.metrics.duration_ms` / `StepMetrics.duration_ms` | Duration is already ms; carry as-is into `duration_ms` (ATIF field exists on both `StepMetrics` and `Action`). |

### 4.3 Content model mapping
| atrain `part.kind` | ATIF `ContentPart.type` | Method |
|---|---|---|
| `text` | `text` | `part.text` → `ContentPart.text`. Adjacent text parts from the same message could be concatenated (ATIF folding rule: adjacent fold-eligible text parts concatenate in place), but atrain emits parts in seq order already; preserve as separate parts unless a consumer-side fold is desired. |
| `thinking` | `reasoning` | `part.text` → `ContentPart.reasoning.text`; `reasoning.summarized`/`signature` omitted (atrain has no such metadata); redacted thinking → `reasoning.text` placeholder with `modified_fields.reasoning.text.redactions`. |
| `tool_call` | (no ContentPart payload; `action` marker) | Emit `ContentPart { type: "action", action_id: <tool_call_id> }` in `Step.content` at the part's seq position; real payload lives in `Step.actions[]`. |
| `tool_result` | (no ContentPart payload; `Action.output`) | `part.text` → `Action.output[]` parts; `part.is_error` → `Action.errored: true` + `Action.error`; `part.duration_ms` → `Action.metrics.duration_ms`. |
| `image` | `image` (`source: MediaSource`) | `part.media_id` → `BlobReference { digest: "urn:sha256:<hex>", media_type, size_bytes }`. Resolve media_type/size from `media.index.jsonl`. Blob bytes → offload to `.atif.tar.zst` at `blobs/sha256/<xx>/<hex>` OR keep inline (lossy re: atrain's pack addressing). |
| `other` | `data` or `other`-equivalent string | ATIF `ContentPartType` is open-vocabulary ending in `\| string`; `other` can be emitted literally, or mapped to `data` with `ContentPart.data`. |

### 4.4 Action mapping (tool_call → tool_result pairing)
ATIF requires `Action.action_id` unique within `trajectory_id` and pairs `tool_call` with its `tool_result` via `source_call_id`-equivalent correlation (atrain uses `tool_call_id` on both sides).

Method:
1. For each `part` with `kind == tool_call`, create `Action { action_id: tool_call_id, name: tool_name, arguments: part.arguments, start_time: message.timestamp }`, register in a trajectory-scoped `actions_by_id` map (mirrors ATIF consolidation's action index).
2. For the matching `part` with `kind == tool_result` and same `tool_call_id`, update the Action in place (ATIF `R2`-style): append output parts, set `errored` from `is_error`, set `error` from redaction markers if present, advance `end_time = max(end_time, part.timestamp)`.
3. Emit `ContentPart { type: "action", action_id }` into `Step.content` at the tool_call part's sequence position so generation order is preserved.
4. Derive optional `Action.canonical` from `tool_name` (e.g., tool name containing "bash"/"shell" → `canonical { type: "shell_command", shell_command: { command, exit_code } }`). This is heuristic; raw `Action.name`/`arguments`/`output` are preserved regardless.

## 5. Metrics mapping

atrain `Usage` (nullable u64: input/output/cache_read/cache_write/reasoning/total) on `session` and `message` → ATIF `StepMetrics` + `FinalMetrics`.

| atrain | ATIF | Method |
|---|---|---|
| `message.tokens.input` | `StepMetrics.input_tokens` | Carry as-is; ATIF invariant requires `input_tokens >= cache_read + cache_write`. |
| `message.tokens.output` | `StepMetrics.output_tokens` | Carry as-is; invariant requires `output_tokens >= reasoning_tokens`. |
| `message.tokens.cache_read` | `StepMetrics.cache_read_tokens` | Carry as-is. |
| `message.tokens.cache_write` | `StepMetrics.cache_write_tokens` | Carry as-is. |
| `message.tokens.reasoning` | `StepMetrics.reasoning_tokens` | Carry as-is. |
| `message.cost` (decimal string) | `StepMetrics.cost_usd` (number) | Convert decimal string → number. `cost_source: "reported"`. |
| `session.tokens` + `session.cost` | `Trajectory.final_metrics` | Roll up across the trajectory's steps: sums of input/output/cache_*/reasoning; cost rollup is all-or-nothing (emit `total_cost_usd` only if every step has `cost_usd`). |
| `message.tokens.total` | not directly carried | ATIF has no `total` field; it is derivable (`input + output`). Omit or record in `Step.modified_fields["tokens.total"]` for round-trip. |
| `message.duration_ms` | `StepMetrics.duration_ms` / `step.end_time - start_time` | Carry into `duration_ms`; alternatively derive from timestamps. |

ATIF's inclusive invariant (`input >= cache_read + cache_write`, `output >= reasoning`) must hold. atrain's `Usage` fields are independent nullable u64s ("MUST NOT derive unreported values"), so if atrain reports `input=100, cache_read=40` the invariant holds trivially; if a source reports inconsistent values, the exporter must either clamp or omit the offending field rather than fabricate.

## 6. Redaction mapping

atrain redacts typed secrets at ingest, replacing text with stable markers like `«redacted:openai-api-key»`. ATIF models redaction via `modified_fields[<path>].redactions[]` (`strategy: omitted|masked|hashed`, `reason: pii|secret|policy|other`, `code`, `count`).

Mapping method:
- Each atrain redaction marker in `part.text` / `message` content → `ContentPart.modified_fields["text"].redactions[]` with `strategy: "masked"`, `reason: "secret"`, `count: <spans>`. The marker text itself remains inline (atrain's marker is the visible placeholder; ATIF requires required fields like `ContentPart.text` to retain a valid placeholder).
- `part.text` truncated by atrain's `max_record_bytes`/`part_chunk` → `ContentPart.modified_fields["text"].truncation` (`original_bytes`, `strategy`, optional `blob` offload). atrain already replaced oversized text with `part_chunk` runs; on export, reassemble chunks first, then apply ATIF truncation if the reassembled text exceeds the inline threshold (16 KiB recommended default).
- Redaction precedes blob offload per ATIF rules; atrain redacts at ingest before any chunking, so order is naturally preserved.

## 7. Lineage and branching synthesis

atrain has **no trajectory-level branching** in the sealed format. ATIF `Trajectory` lineage fields are optional, so the direct mapping is:

- Every trajectory: `parent_trajectory_id` omitted, `ancestor_trajectory_ids: []`, `child_trajectory_ids: []`, `trajectory_depth: 0`, `parent_reason` omitted, `status` derived from last message's `stop_reason` (completed/cancelled/etc. → per ATIF Phase 3 derivation).
- `session.parent_session_id` / `session.root_session_id`: not mapped into `Trajectory.parent_*` (ATIF links trajectories, not sessions). Preserve only via `Trajectory.extensions["com.atrain.parent_session_id"]` if round-trip fidelity is required.
- No Delta/Self-Contained mode decision: all trajectories are self-contained root trajectories (`first_step_id: 1`, `parent_steps_excluded` omitted).

If a consumer requires lineage, it must be reconstructed heuristically (e.g., sessions sharing `root_session_id` → sibling trajectories with `parent_reason: "fork"`), but that is outside the direct mapping and invents relationships atrain does not record.

## 8. Packaging and blob method

atrain media: `part.media_id` → `media.index.jsonl` (`id`, `media_type`, `raw_size`, `pack`, `offset`, `length`) → `pack-NNNN.pack.zst` blob.

ATIF blobs: `BlobReference { digest: "urn:sha256:<hex>", uri, media_type, size_bytes, filename }`; optional offload to `.atif.tar.zst` at `blobs/sha256/<xx>/<hex>`.

Mapping options:
1. **Inline media (lossy re: addressing)**: Embed image/audio bytes as base64 in `ContentPart.source` or keep `part.media_id` as an opaque string in `extensions`. Simple; loses atrain's pack addressing and deduplication.
2. **Content-addressed offload (fidelity)**: Compute `urn:sha256:<hex>` over the blob (re-hash; atrain uses blake3, ATIF uses sha256 — different algorithms), write blob to `.atif.tar.zst` at `blobs/sha256/<xx>/<hex>`, reference via `BlobReference`. Preserves addressability but requires repackaging and re-hashing; atrain's `media_id` (blake3) is preserved only via `modified_fields`/`extensions`.
3. **Uri passthrough**: Set `BlobReference.uri` to an atrain-relative path (e.g., `media/packs/...`) without embedding bytes. Consumer must have access to the atrain archive; not self-contained.

For an atrain → ATIF export, option 2 is the spec-compliant self-contained method; option 1 is simplest if media is out of scope.

## 9. Extension / round-trip method

ATIF standardizes `"com.harborframework.v1"` for ATIF v1.x round-trip, and allows arbitrary reverse-DNS namespaces. To make atrain → ATIF → atrain round-trip lossless, atrain-specific fields with no ATIF equivalent should be carried in namespaced extensions:

- `"com.atrain.shard"`: `shard_id`, `shard_header` fields, `logical_sha256`, `file_sha256`, seal order.
- `"com.atrain.record"`: original atrain `record.type` per line, `v`, `seq` positions.
- `"com.atrain.media"`: `media_id` (blake3), pack offset/length addressing.
- `"com.atrain.links"`: `links/commits.jsonl`, `links/messages.jsonl` entries.
- `"com.atrain.manifest"`: `atrain.toml` contents.
- `"com.atrain.annotation"`: `annotations.jsonl` entries as `ExtensionRecord` lines.

Without these extensions, the following atrain information is **lost** in a plain ATIF export: shard identity and hashes, canonical byte ordering, pack-level media addressing, git link maps, and the `part_chunk` chunk boundaries (reassembled away).

## 10. Loss analysis (fidelity by element)

| Element | atrain → ATIF | Loss? | Mitigation |
|---|---|---|---|
| session/message/part records | Session → Trajectory/Step; part → ContentPart/Action | None (structural) | — |
| part_chunk chunk boundaries | Reassembled; ATIF has no chunking | **Yes** — chunk boundaries lost | `modified_fields["text"].truncation` + reassembled text; keep `com.atrain.record` extension |
| shard_header/footer hashes | Not in ATIF core model | **Yes** | `com.atrain.shard` extension |
| media pack offset/length | `BlobReference.digest`/`uri` | Partial — addressing scheme changes | `com.atrain.media` extension or uri passthrough |
| canonical JSONL byte order | ATIF has no byte-canonicalization requirement | **Yes** — writer-stable bytes lost | Not representable in ATIF |
| `session.parent_session_id`/`root_session_id` | No ATIF session→session link | **Yes** (lineage) | `Trajectory.extensions` |
| links/commits + links/messages | No ATIF git-link concept | **Yes** | `com.atrain.links` extension |
| `atrain.toml` manifest | Not in ATIF | **Yes** | `com.atrain.manifest` extension |
| timestamps epoch-ms | RFC 3339 | None (lossless conversion) | — |
| Usage metrics | StepMetrics/FinalMetrics | None (with invariant care) | Omit fields that break the inclusive invariant |
| redaction markers | modified_fields.redactions | None | — |
| thinking text | ContentPart.reasoning | None | — |
| tool_call/tool_result pairing | Action + action marker | None | — |

## 11. Resolved questions

- **`trajectory_id`**: map to `"atrain:<session.id>"` (decided). `session_id` carries the same UUID v5; `trajectory_id` is namespaced to avoid collapsing the two identifier spaces.
- **Interleaved text/tool parts**: emit `{ type: "action", action_id }` markers into `Step.content` at the exact part sequence positions, preserving the original interleaving order. The real tool payload (`name`, `arguments`, `output`, `canonical`) lives in `Step.actions[]` keyed by `action_id` (`tool_call_id`). Markers and actions share the same `action_id` so consumers can correlate them. This matches ATIF's expectation that `ContentPart` and `Action` are interleaved in generation order.
- **`message.stop_reason`**: pass through directly to ATIF `Step.stop_reason` (decided). ATIF's vocabulary is open, so any harness-supplied value is valid.
- **Oversized parts**: apply ATIF truncation + `BlobReference` offload. Any reassembled `ContentPart.text` or `Action.output` exceeding the inline threshold (ATIF default 16 KiB; atrain's default `max_record_bytes` is 8 MiB with `part_chunk` above that) gets `modified_fields[].truncation` (`original_bytes`, `strategy`, optional `blob`) and the full payload moved to a `.atif.tar.zst` blob at `blobs/sha256/<xx>/<hex>`. Redaction runs before blob offload per ATIF rules. Preserve original `part_chunk` boundaries via the `com.atrain.record` extension if round-trip fidelity is needed.
- **`meta.manifest`**: emit it (decided, as recommended). Populate `meta.manifest` with lightweight summary fields from `atrain.index.jsonl`/`atrain.sessions.jsonl` (agent, trajectory status, step_count, first/last step id, start/end time, final_metrics, tags); MUST NOT inline large catalogs per the ATIF spec.

## 12. Summary

The recommended atrain → ATIF method is **Method A**: each atrain `session` → one root ATIF `Trajectory`, each `message` → one `Step`, each `part` → `ContentPart`/`Action` pair, packaged as a `.atif.jsonl` (optionally `.atif.tar.zst` if media are offloaded). IDs convert from UUID v5 to `trajectory_id`/`session_id`/`step_id`/`action_id`; timestamps convert from epoch-ms to RFC 3339; metrics convert from `Usage` to `StepMetrics`/`FinalMetrics` subject to ATIF's inclusive invariant; redaction markers convert to `modified_fields.redactions`; media convert from blake3 pack-addressed refs to sha256 `BlobReference`s. atrain-specific information with no ATIF equivalent (shard hashes, pack addressing, git links, manifest, chunk boundaries) is preserved only via namespaced `extensions` (e.g., `"com.atrain.*"`) or is lost. ATIF's native lineage/branching model is unused (all root trajectories) unless session forks are heuristically reconstructed into `extensions`.

## 13. CLI entry point and command design

ATIF is a *different abstraction* from `archive export` (single-session md/json/jsonl dump): it is a multi-document interchange format (sessions + trajectories + steps, with lineage) producing `.atif.jsonl` (NDJSON) or `.atif.tar.zst` (packaged blobs). It therefore should **not** be shoehorned into `archive export --format atif`. Instead, add a new top-level command group mirroring `archive <action>`:

```sh
# Export one session as ATIF trajectories NDJSON to stdout
atrain atif export <session-prefix>

# Export one session to a packaged tar.zst with blobs
atrain atif export <session-prefix> --out session.atif.tar.zst --format atif-tar-zst

# Export all accessible sessions across the three tiers
atrain atif export --out archive.atif.jsonl --source pig --since <ms> --until <ms>

# Export one committer's sessions
atrain atif export --author-hash <8-char-hex> --out archive.atif.jsonl
```

### Flags

| Flag | Meaning |
|---|---|
| `<session-prefix>` | Optional; resolve one session by prefix (like `archive export <id>`). Omit = export all accessible sessions across sealed/staged/unstaged tiers.
| `--out PATH` | Output file. Default: stdout (raw `.atif.jsonl` NDJSON stream).
| `--format atif-jsonl\|atif-tar-zst` | Document/packaging format. Default `atif-jsonl`.
| `--session PREFIX` | Alternative session filter.
| `--since`/`--until` MS | Epoch-ms inclusive window (matches `recent` and `archive ls`).
| `--source KIND` | pi/pig/opencode/codex/antigravity/claude/deepseek.
| `--author-hash HASH` | 8-char registered committer hash.
| `-n/--limit N` | Cap number of trajectories/sessions exported.
| `--json` | Emit a JSON envelope (`{ok, data, warnings}`) on stdout instead of raw ATIF, consistent with other commands.

### Code placement

- `crates/atrain-cli/src/commands.rs`: new `Command::Atif { action: AtifAction }` variant + `AtifAction::Export { ... }` args + `atif_export()` function.
- `crates/atrain-core/src/`: new `atif.rs` module (or under `export/`) with the atrain→ATIF mapping logic, registered in `lib.rs` under `#[cfg(feature = "native")]` like `recent.rs`.
- `crates/atrain-cli/src/main.rs`: dispatch arm (skips `emit` for raw ATIF on stdout when `--json` is absent; wraps in envelope when `--json` is passed).

### Read-only guarantee

Like `recent`, ATIF export is **read-only**: no cursor advance, no fragment writes, no auto-stage, no shard writes. It only reads sealed shards + staged + unstaged sources (the same three tiers as `recent`) and produces an ATIF document.

### Recommendation

**`atrain atif export [session-prefix] --out file.atif.jsonl`** as a new top-level command group. It is explicit, does not overload the single-session `archive export`, and leaves room for future ATIF actions (e.g., `atrain atif validate`, `atrain atif convert`).

No code was written or proposed in this research.
