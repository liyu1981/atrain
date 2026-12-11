# Shard Reorg — Deferred Decision

**Status**: deferred (not v1 blocking). This plan outlines how to transition from the
current date-based shard layout to a committer‑namespaced layout without breaking
any existing invariants.

---

## Current layout (v1)

```
atrain/shards/
  YYYY/
    MM/
      <uuid>.jsonl.zst          # content‑determined shard ID
atrain/atrain.index.jsonl      # one line per shard: path, record count, first/last msg IDs
atrain/atrain.sessions.jsonl   # one line per session → shard ID + offset
```

**Invariants preserved today**

- Shard IDs = `v5("atrain/part", "{message_id}:{seq}:{kind}")` → deterministic from message content.
- `atrain query rebuild` re‑projects existing shards without re‑scanning source.
- Part IDs (`message_id:seq:kind`) are also deterministic → query FTS hits are stable.
- Seal is idempotent: replaying the same messages into the same repo produces identical shard files.

---

## Goal

Add **committer isolation** so that different users/machines writing to the same
archive do not overwrite each other's shard files, while keeping:

1. **All existing invariants intact** (no rebuild breakage).
2. **Zero data loss** during migration.
3. **Optional future cleanup** of old layout after grace period.

---

## Recommended migration path (incremental, lowest risk)

### Phase 0 — Prerequisite: wire `[author]` into git commits

- Ensure `atrain.toml [author]` is filled and `git commit` uses
  `-c user.name=… -c user.email=…` (see decision #15 in `doc/decisions.md`).
- Commiter identity is available at seal time → used to compute the namespace prefix.

### Phase 1 — Augment shard path (no filename change)

During seal, write shards to:

```
atrain/shards/<8-hex-blake2b(author_name+author_email)>/
  YYYY/
    MM/
      <uuid>.jsonl.zst         # same content‑determined UUID as before
atrain/atrain.index.jsonl      # add optional `committer_hash` field (backward‑compatible)
atrain/atrain.sessions.jsonl   # unchanged
```

**What changes**

- Only the **top‑level directory** is new; `YYYY/MM/` sub‑structure stays exactly as before.
- Shard IDs are *unchanged* → `atrain query rebuild` needs **no modifications**.
- Index lines still parse as `<path>/<uuid>.jsonl.zst`; the extra prefix is invisible to
  standard parsers (treated as opaque path prefix).

**Migration sub‑step**: on the **first seal after upgrade**, move any existing
`atrain/shards/YYYY/MM/<uuid>.jsonl.zst` shards into
`atrain/shards/<committer_hash>/YYYY/MM/<uuid>.jsonl.zst`. The move is atomic
(`rename`) so no partial‑state windows.

### Phase 2 — (Optional, future) Drop date sub‑dirs

After a grace period (e.g. two releases), add housekeeping that prunes old
`atrain/shards/YYYY/MM/` directories for users who have sealed at least once with
the new layout. The index entry for those shards can be marked stale and cleaned
up during `atain query rebuild`.

### Phase 3 — (Optional) Conversation‑pack filenames

If later desired, filenames can also be renamed from `<uuid>.jsonl.zst` to a
content‑hash based name, but this **requires a v2 format break** and is out of
scope for v1. The current plan stops at Phase 1.

---

## Migration checklist

| Step | Action | Owner | Notes |
|------|--------|-------|-------|
| 0 | Wire `[author]` into `git commit` `-c user.name/-c user.email` | atrain-core/save.rs | Already have `AuthorSection` in config; just need to pass flags. |
| 1 | Compute `committer_hash = blake2b(name||email)[:8]` at seal time | seal.rs | 8 hex chars → short readable prefix (e.g. `a1b2c3d4`). |
| 2 | Create shards at `atrain/shards/<hash>/YYYY/MM/…` | seal.rs | Keep `YYYY/MM/` for now; only add top‑level dir. |
| 3 | Enrich `atrain.index.jsonl` with optional `committer_hash` field | archive.rs | Backward‑compatible; omit if absent (old indexes parse fine). |
| 4 | Auto‑migrate existing shards on first seal | seal.rs | `std::fs::rename` from old path → new path with hash prefix. |
| 5 | (Optional, later) Prune old `YYYY/MM/` dirs after grace period | doctor.rs / housekeeping | Only for users who have sealed with new layout. |

---

## Risks & mitigations

| Risk | Mitigation |
|------|-----------|
| **User never seals after upgrade** — old layout persists indefinitely. | Graceful: old layout always readable; no forced migration. |
| **External tools parse `atrain/index.jsonl`** and hard‑code `atrain/shards/`. | Document the new prefix; the optional `committer_hash` field lets parsers detect it. |
| **`atrain query rebuild` on a mixed repo** (some shards old layout, some new). | Rebuild reads shard metadata from index; as long as index is regenerated after seal, it sees all shards regardless of layout. |
| **Git history confusion** — `git log` shows same commit messages. | Desired — commit messages are `atrain: save sealed shards`; committer identity is in git's own `author` field, separate from atrain's shard organization. |
| **Disk usage duplicate shards during migration period**. | Migration moves (not copies) existing shards into new dir; one‑pass cleanup after all users have sealed once. |

---

## Decision references

- **Decision 14** (`doc/decisions.md`): shard organization with committer separation — top‑level committer hash directory placed above content‑determined shard IDs, preserving query‑layer invariants.
- **Decision 15** (`doc/decisions.md`): shard reorg analysis recorded as ADR in this file.

---

## When to revisit

- **Immediately**: if multi‑committer corruption is observed in the wild.
- **After v1 release**: if the committer‑hash prefix proves unnecessary (e.g. all users have separate repos).
- **Post‑v1**: if conversation‑pack‑based filenames are desired (would require v2 format).
