# Atrain Spec

**A generic archive format for agentic session trajectories.**

This document defines the *atrain archive format*: a content-addressable,
append-only archive for the histories of AI-agent sessions (prompts,
responses, tool calls, results, events, costs, binary attachments). The
format is deliberately **general**: it describes sessions, not any particular
harness. Any agent tool — CLI, TUI, browser agent — can map its session
history onto atrain records; the `atrain` project in this repository is the
reference implementation that ingests several harness stores, seals shards,
and serves the archive.

The key words MUST/MUST NOT/SHOULD/SHOULD NOT/MAY are to be interpreted as in
RFC 2119. A conforming archive is a directory tree (the **archive folder**)
whose files follow this spec; local caches outside the archive folder are
non-normative. Derived caches are regenerable; local staging may contain
sessions that have not yet been sealed.

---

## 1. Conventions

### 1.1 Canonical JSONL

Every file in the archive is *JSONL*: one JSON object per line. Canonical
bytes MUST be:

- UTF-8, no BOM.
- Object keys sorted lexicographically (RFC 8785 JCS as reference).
- No insignificant whitespace; exactly one `\n` after each object, including
  the last line.

Readers MUST tolerate unsorted keys and stray whitespace (they are a
serialization detail); writers MUST NOT emit them in committed files, because
hashes are computed over canonical bytes.

### 1.2 Records

- Every record carries `v`, the record-format version (currently `1`).
- Unknown JSON fields on any record MUST be preserved verbatim on
  round-trip (implementations keep them in a catch-all map), so future
  versions never need a migration for forward-compatible additions.
- Unknown record `type` values MUST be treated as opaque: skipped for
  semantics, preserved for storage.

### 1.3 Scalars

- All timestamps are UTC epoch **milliseconds**.
- Fractions — notably cost — are **decimal strings** (e.g. `"0.0003729"`),
  never binary floats, so canonical bytes and hashes are stable.
- IDs are UUID strings (atrain-generated ones are UUID v5; annotation ids and
  shard ids are UUID v4).
- `metadata` objects are implementation-defined JSON; readers MUST treat them
  as opaque.

### 1.4 Scope

Normative: everything under the archive folder (`atrain/` by default) plus
the root `.gitattributes` LFS rules. Non-normative: `.atrain/` local state
(staging cursors, locks, logs, query DB) — see §11.

---

## 2. Repository layout

```
<archive_root>/
  atrain.toml             manifest (plain Git)
  atrain.index.jsonl      shard catalog (plain Git; append on seal)
  atrain.sessions.jsonl   session catalog (plain Git; append on seal)
  annotations.jsonl       session tags/notes (plain Git, append-only)
  links/
    commits.jsonl         commit → messages map (generated, committed)
    messages.jsonl        message → commit mentions (generated, committed)
  media/
    media.index.jsonl     media blob index (plain Git)
    pack-0001.pack.zst …  binary media packs (Git LFS)
  shards/
    <committer-hash>/<YYYY>/<MM>/<shard_id>.jsonl.zst   (Git LFS)
```

- `<committer-hash>`: 8-char lowercase hex, `blake3(name|email)[:8]` of a
  registered author (§3.3). Shards are grouped per committer and per calendar
  year/month of sealing.
- `<shard_id>`: a UUID v4 string, unique across the archive.
- Pack files: `pack-%04d.pack.zst`, allocated sequentially.

`.gitattributes` MUST track exactly the binary artifacts with Git LFS:

```
/atrain/shards/**/*.jsonl.zst filter=lfs diff=lfs merge=lfs -text
/atrain/media/**/*.pack.zst  filter=lfs diff=lfs merge=lfs -text
```

The manifest and all plain-text catalogs stay in plain Git so they diff and
review like code.

---

## 3. Manifest — `atrain.toml`

TOML. Unknown keys MUST be rejected (`deny_unknown_fields` semantics), so the
schema is closed and versioned.

### 3.1 Top level

| Field | Type | Default | Meaning |
|---|---|---|---|
| `manifest_version` | u32 | — (required) | Schema version; currently `1`. |
| `[project]` | table | `{}` | Project metadata (below). |
| `[[authors]]` | array | `[]` | Registered committers (below). |
| `[tool]` | table | `{}` | Tooling metadata (below). |
| `[archive]` | table | defaults | Paths and codecs (below). |
| `[seal]` | table | defaults | Sealing size policy (below). |
| `[media]` | table | defaults | Media policy (below). |
| `[query]` | table | defaults | Local derived-state paths (below). |
| `[privacy]` | table | defaults | Redaction policy (below). |
| `[git]` | table | defaults | Git/LFS behavior (below). |
| `[sources.<hash>.<kind>]` | map | `{}` | Per-committer source sets (§3.7). |

### 3.2 `[project]`, `[[authors]]`, `[tool]`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `project.name` | string? | none | Human project name. |
| `project.description` | string? | none | One-line description. |
| `project.repository` | string? | none | Canonical repo URL. |
| `project.license` | string? | none | SPDX id. |
| `authors[].name` | string | required | Committer name. |
| `authors[].email` | string | required | Committer email. |
| `authors[].hash` | string? | computed | `blake3(name\|email)[:8]`; writers may omit and let readers derive. |
| `tool.schema_version` | u32 | `1` | Manifest schema version. |
| `tool.min_version` | string? | none | Minimum atrain tool version. |
| `tool.created_at` | string? | none | Creation timestamp. |

### 3.3 `[archive]`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `shard_dir` | path | `atrain/shards` | Root of shard trees. |
| `media_dir` | path | `atrain/media` | Root of media packs/index. |
| `index_file` | path | `atrain/atrain.index.jsonl` | Shard catalog. |
| `sessions_file` | path | `atrain/atrain.sessions.jsonl` | Session catalog. |
| `annotations_file` | path | `atrain/annotations.jsonl` | Annotation catalog. |
| `record_codec` | string | `jsonl` | Record encoding inside shards (`jsonl`; `cbor` reserved). |
| `compression` | string | `zstd` | Shard compression. |
| `zstd_level` | u32 | `9` | zstd level for shards. |
| `zstd_long` | u32 | `27` | zstd long-distance matching. |
| `dictionary` | path? | none | Optional zstd dictionary. |

### 3.4 `[seal]`

Size policy in bytes; sealing MUST never produce a shard over the hard max and
MUST abort the commit over the absolute max.

| Field | Default | Meaning |
|---|---|---|
| `shard_target_uncompressed_bytes` | `268435456` (256 MiB) | Trigger size for opening a new shard. |
| `shard_target_compressed_bytes` | `67108864` (64 MiB) | Soft target for compressed shard size. |
| `shard_hard_max_bytes` | `268435456` | Shard cap; new shards open before exceeding. |
| `commit_absolute_max_bytes` | `536870912` | Hard commit cap; a shard that would exceed fails. |
| `seal_policy` | `"size"` | Currently the only policy. |
| `max_record_bytes` | `8388608` (8 MiB) | Parts above this become `part_chunk` runs. |
| `payload_chunk_bytes` | `4194304` (4 MiB) | Chunk size for oversized payloads. |

### 3.5 `[media]`, `[query]`, `[privacy]`, `[git]`

| Field | Default | Meaning |
|---|---|---|
| `media.store_images` | `"separate"` | `"separate"`: blobs go to packs, never inline. |
| `media.pack_target_bytes` | 64 MiB | Soft pack size target. |
| `media.pack_hard_max_bytes` | 256 MiB | Hard pack cap. |
| `query.query_db` | `.atrain/query.db` | Derived query DB location (local). |
| `query.staging_dir` | `.atrain/staging` | Local staging area (local). |
| `query.cache_dir` | `.atrain/cache` | Local cache (local). |
| `query.fts` | `"local"` | Full-text search backend selector. |
| `privacy.redact` | `true` | Redact secrets (tokens, keys) at ingest. |
| `privacy.extra_patterns` | `[]` | Extra redaction patterns. |
| `privacy.store_home_paths` | `true` | Keep `$HOME` paths as-is vs. rewrite. |
| `git.lfs` | `true` | Use Git LFS for shards/media. |
| `git.auto_push` | `false` | Push after commit. |
| `git.commit_prefix` | `"atrain: "` | Archive commit message prefix. |

### 3.6 `[sources.<hash>]` — source sets

Keys MUST be 8-char lowercase hex equal to a registered author's hash. Each
kind is optional; an *absent* kind means "no source for this committer"
(a present-but-disabled block means the same when `enabled = false`).

| Field | Type | Default | Meaning |
|---|---|---|---|
| `enabled` | bool | `true` | Scan this store. |
| `root` | path? | well-known default | Session-store root (`~` allowed). |
| `extra_roots` | paths | `[]` | Additional roots adopted regardless of cwd (legacy stores). |

Per kind:

- `pi`, `pig`, `codex`, `antigravity`, `claude`, `deepseek`: the table above
  (`SourceToggle`).
- `opencode`: `enabled` (default `true`), `db` (path? to the opencode SQLite
  store, default well-known), `extra_roots` (session cwd roots adopted
  regardless of cwd, default `[]`), `snapshot` (default `"auto"`).

Well-known default roots (per kind): `~/.pi/agent/sessions`,
`~/.pig/agent/sessions`, `~/.codex/sessions`,
`~/.gemini/antigravity-cli/brain`, `~/.claude/projects`,
`~/.dsh/sessions`, `~/.local/share/opencode/opencode.db`.

---

## 4. Record model (shard stream)

A shard is a canonical JSONL stream (§1.1) whose lines are records tagged by
`type` (snake_case). Stream order MUST be:

1. one `shard_header`;
2. for each session, in seal order: the `session` record, then its
   `message` records ordered by `seq`, each followed by its `part` records
   ordered by `seq` (oversized texts replaced by `part_chunk` runs), with
   `session_event` records interleaved by their own `seq` position;
3. one `shard_footer`.

All record tables: "—" marks optional (absent when null).

### 4.1 `shard_header`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `shard_id` | string | UUID v4, unique. |
| `record_codec` | string | `jsonl`. |
| `compression` | string | `zstd`. |
| `dict_version` | string? | zstd dictionary version, if used. |
| `tool_version` | string | atrain version that sealed the shard. |
| `created_at` | i64 | Seal time, epoch ms. |
| `source_kinds` | string[] | Kinds present, e.g. `["pi","pig"]`. |
| `metadata` | object | Opaque. |

### 4.2 `session`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `id` | string | atrain session id (UUID v5, stable). |
| `source_id` | string | atrain source id (UUID v5). |
| `source_kind` | string | `pi` / `pig` / `opencode` / … |
| `project_id` | string? | Project the session ran in. |
| `external_id` | string? | Harness-side session id. |
| `parent_session_id` | string? | Fork parent. |
| `root_session_id` | string? | Root of the fork tree. |
| `title` | string? | Human title, if the source had one. |
| `cwd` | string? | Working directory. |
| `agent` | string? | Agent/harness name. |
| `model_provider` | string? | e.g. `openrouter`. |
| `model_id` | string? | e.g. `deepseek/deepseek-v4.1-flash`. |
| `started_at` | i64 | Epoch ms. |
| `ended_at` | i64? | Epoch ms. |
| `tokens` | Usage? | Token usage (§4.8). |
| `cost` | string? | Decimal-string USD cost, if reported. |
| `raw_path` | string? | Original source path (provenance). |
| `raw_hash` | string? | Hash of the original source file. |
| `metadata` | object | Opaque. |

### 4.3 `message`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `id` | string | Message id. |
| `session_id` | string | Owning session. |
| `external_id` | string? | Harness-side message id. |
| `seq` | u64 | Position within the session. |
| `parent_id` | string? | Parent message (reply chains). |
| `role` | string | `user` / `assistant` / `system` / `tool_result` (normalized). |
| `timestamp` | i64 | Epoch ms. |
| `model_provider` | string? | If the turn reported it. |
| `model_id` | string? | If the turn reported it. |
| `stop_reason` | string? | Harness stop reason. |
| `duration_ms` | i64? | Turn latency. |
| `tokens` | Usage? | Turn usage. |
| `cost` | string? | Turn cost, decimal string. |
| `response_id` | string? | Provider response id. |
| `metadata` | object | Opaque. |

### 4.4 `part`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `id` | string | Part id. |
| `message_id` | string | Owning message. |
| `session_id` | string | Owning session. |
| `seq` | u64 | Position within the message. |
| `kind` | string | `text` / `thinking` / `tool_call` / `tool_result` / `image` / `other`. |
| `text` | string? | Content for text-ish kinds; absent when oversized (see `part_chunk`). |
| `media_id` | string? | Image kinds: blake3 id into the media index (§8); bytes never inline. |
| `tool_call_id` | string? | Tool-call correlation id. |
| `tool_name` | string? | Tool name for `tool_call`. |
| `arguments` | JSON? | Tool arguments object. |
| `is_error` | bool? | Tool-result error flag. |
| `duration_ms` | i64? | Tool duration. |
| `metadata` | object | Opaque. |

### 4.5 `part_chunk`

Ordered slices of an oversized text/JSON part; readers reassemble by
`chunk_index` and `offset`.

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `part_id` | string | The part this continues. |
| `message_id`, `session_id` | string | Ownership. |
| `seq` | u64 | Position within the message. |
| `chunk_index` | u64 | 0-based chunk ordinal. |
| `chunk_count` | u64 | Total chunks. |
| `offset` | u64 | Byte offset of `text` in the reassembled payload. |
| `text` | string | Chunk bytes. |
| `metadata` | object | Opaque. |

### 4.6 `session_event`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `id` | string | Event id. |
| `session_id` | string | Owning session. |
| `seq` | u64 | Position within the session run. |
| `event_type` | string | `model_change`, `thinking_level_change`, `context_edit`, compaction, … (open vocabulary). |
| `timestamp` | i64 | Epoch ms. |
| `data` | JSON | Normalized adapter payload. |
| `metadata` | object | Opaque. |

### 4.7 `media_ref`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `id` | string | `blake3(content)` hex. |
| `media_type` | string | MIME type, e.g. `image/png`. |
| `raw_size` | u64 | Uncompressed blob size. |
| `metadata` | object | Opaque. |

### 4.8 `shard_footer`

| Field | Type | Meaning |
|---|---|---|
| `v` | u32 | Record version. |
| `record_count` | u64 | Every line in the shard, header+footer included. |
| `session_count` | u64 | Number of `session` records. |
| `logical_sha256` | string | §5.2. |
| `created_at` | i64 | Epoch ms. |
| `metadata` | object | Opaque. |

### 4.9 Usage object (`tokens`)

All fields nullable u64: `input`, `output`, `cache_read`, `cache_write`,
`reasoning`, `total`. Implementations MUST NOT derive values the source did
not report.

---

## 5. Shard files

### 5.1 Container

`shards/<committer-hash>/<YYYY>/<MM>/<shard_id>.jsonl.zst`: a **single zstd
frame** over the canonical JSONL record stream (§4). `bytes` in the catalog is
the compressed size, `uncompressed_bytes` the decompressed size.

### 5.2 Integrity hashes

Despite the `*_sha256` field names (historical), both digests are **blake3
hex**:

- `logical_sha256`: blake3 over the canonical bytes of header+body,
  **excluding the footer**. Also stored in the footer and the index.
- `file_sha256`: blake3 over the compressed file bytes.

A reader MUST verify `file_sha256` on fetch and `logical_sha256` after
decompression, and MUST reject mismatches.

### 5.3 Immutability

Shards are immutable once sealed: implementations MUST NOT edit a shard file
in place. Corrections produce new sessions; growth of a live session is staged
and sealed as new shards (incremental cursors live outside the archive, §11).
An implementation MAY provide an explicit compaction operation that copies
existing session records unchanged into replacement shards and replaces the
current shard and session catalog entries. Compaction MUST preserve each
session's ID and logical hash, and MUST verify replacement shards before
removing the old shard files. It does not rewrite Git history; the replacement
and deletions are recorded in a later commit.

---

## 6. Catalogs

### 6.1 Shard catalog — `atrain.index.jsonl`

One line per currently indexed shard, in seal order. Normal sealing appends
entries; explicit compaction may rewrite this catalog to describe replacement
shards:

| Field | Type | Meaning |
|---|---|---|
| `shard_id` | string | UUID v4. |
| `path` | path | Repo-relative shard file. |
| `record_codec` | string | `jsonl`. |
| `compression` | string | `zstd`. |
| `tool_version` | string | Sealing tool version. |
| `created_at` | i64 | Seal time. |
| `source_kinds` | string[] | Kinds present. |
| `logical_sha256` | string | §5.2. |
| `file_sha256` | string | §5.2. |
| `bytes` | u64 | Compressed size. |
| `uncompressed_bytes` | u64 | Decompressed size. |
| `record_count` | u64 | All lines. |
| `session_count` | u64 | Sessions sealed. |
| `session_first_started_at` | i64 | Earliest session start in shard. |
| `session_last_started_at` | i64 | Latest session start in shard. |

### 6.2 Session catalog — `atrain.sessions.jsonl`

One line per currently indexed session, in shard order. Normal sealing appends
entries; explicit compaction may rewrite this catalog to point to replacement
shards:

| Field | Type | Meaning |
|---|---|---|
| `session_id` | string | Session id. |
| `shard` | path | Repo-relative shard path owning it. |
| `shard_id` | string | Owning shard id. |
| `source_kind` | string | Source kind. |
| `project_id` | string? | Project, if known. |
| `title` | string? | Title, if known. |
| `started_at` | i64 | Epoch ms. |
| `ended_at` | i64? | Epoch ms. |
| `model_provider` | string? | Provider. |
| `model_id` | string? | Model. |
| `record_count` | u64 | Records in the session run. |
| `message_count` | u64 | Messages in the session run. |
| `session_hash` | string | blake3 over the session's canonical records. |

---

## 7. Annotations — `annotations.jsonl`

Append-only; human metadata layered over immutable records:

| Field | Type | Meaning |
|---|---|---|
| `id` | string | UUID v4, generated at append time. |
| `session_id` | string | Target session. |
| `kind` | string | `tag` or `note`. |
| `value` | string | Tag value or note text. |
| `created_at` | i64 | Epoch ms. |

---

## 8. Media — `media/`

Binary blobs never live in the record stream. Parts reference blobs by
`media_id` (§4.4).

### 8.1 Index — `media.index.jsonl`

| Field | Type | Meaning |
|---|---|---|
| `id` | string | blake3(content) hex; the `media_id`. |
| `media_type` | string | MIME type. |
| `raw_size` | u64 | Uncompressed size. |
| `pack` | path | Repo-relative pack path. |
| `offset` | u64 | Offset in the **decompressed** pack stream. |
| `length` | u64 | Blob length. |

### 8.2 Packs — `pack-NNNN.pack.zst`

A single zstd frame over the concatenated raw blob stream. `offset`/`length`
address the decompressed stream. Extraction MUST verify the blob re-hashes to
`id` and reject mismatches ("corrupt pack" / "hash mismatch").

---

## 9. Links — `links/`

Generated at seal time and committed so readers can resolve cross-references
without scanning. Derived artifacts: safe to rebuild; never hand-edited.
Resolution vocabulary is the repo's commit shas (`git rev-list --all`);
unresolved or ambiguous tokens keep `sha: null`.

### 9.1 `commits.jsonl`

One line per commit referenced by archive text:

| Field | Type | Meaning |
|---|---|---|
| `committer` | string | Author hash from the manifest, empty when unregistered. |
| `date` | string | Commit date, RFC 3339. |
| `parents` | string[] | Parent shas. |
| `messages` | object[] | `{message_id, session_id}` pairs mentioning this commit. |

### 9.2 `messages.jsonl`

One line per message containing hash-like tokens:

| Field | Type | Meaning |
|---|---|---|
| `mentions` | object[] | `{token, form, sha, kind}` below. |
| `message_id` | string | Message. |
| `session_id` | string? | Session. |
| `ts` | i64? | Message time. |

`mentions` entries: `token` (as written, lowercased), `form` (`long` = 40-hex,
`short` = 7–12-hex), `sha` (resolved commit or `null`), `kind` (`url` when the
token sits right after `/commit/`, else `text`).

---

## 10. Git integration

- LFS: shards and media packs MUST go through the Git LFS filter; catalogs,
  manifest, links, and annotations stay plain text in plain Git.
- Archive commits stage **only** archive paths (shards, catalogs, manifest,
  media, links, `.gitattributes`, and `.gitignore` while its pending change is
  the archive's own) — never a blanket add.
- A pre-commit hook SHOULD block commits whose staged shards would bypass LFS
  or whose archive check fails; `atrain commit -m …` is the supported entry
  point (interactive editors are not allowed in automation).

---

## 11. Derived state (non-normative)

`.atrain/` — staging, source cursors, locks, logs, and `query.db` — is repo-local
state and MUST never be committed. The query DB is a denormalized projection for
search/UI and MUST be rebuildable from the archive with `atrain cache rebuild`;
it is never source of truth. Stage cursors can be recreated by resetting them,
which causes source files to be processed again. Staging may contain sessions
that have not yet been sealed, so it cannot be reconstructed from the archive
and MUST be preserved until those sessions are sealed or intentionally discarded.

---

## 12. Conformance summary

A conforming writer:

1. emits canonical JSONL (§1.1) and the record model (§4) with `v = 1`;
2. seals immutable shards with both integrity hashes (§5.2) and appends the
   two catalogs (§6);
3. stores binary blobs only via media packs with hash-verified extraction
   (§8);
4. keeps the manifest closed-schema (§3) and sources per registered committer;
5. treats `.atrain/` as disposable (§11).

A conforming reader:

1. verifies `file_sha256` / `logical_sha256` and refuses corrupt shards;
2. tolerates unknown fields and record types (§1.2);
3. resolves blobs through the media index (§8) and cross-references through
   the catalogs (§6) and links (§9) without regenerating them.
