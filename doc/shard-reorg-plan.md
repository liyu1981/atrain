# Shard Reorg — v1 must-do (core next thing)

**Status**: core change for v1 — shard IDs changed to UUID v5 for committer separation.
Since this is a fresh archive (only user), existing shards can be rebuilt from scratch.

---

## Why change shard IDs

Current shard IDs are administrative (`timestamp-machine8-sequence`), not content-determined.
This change makes them UUID v5, consistent with other archive IDs (`part_id`, `message_id`, `source_id`).
Enables committer-namespaced shard directories while keeping `atrain query rebuild` functional.

---

## New shard ID format

```
# Before (administrative, varies across clones):
2026-12-10T01-04-55Z-a1b2c3d4-0001.jsonl.zst

# After (deterministic UUID v5, same content+author → same ID across repos):
a1b2c3d4-e5f6-7890-abcd-ef1234567890.jsonl.zst
```

Derived from: `v5("atrain/shard", "{author_hash}:{session1_id}:{session2_id}:...")`.

Same author + same sessions → same shard ID everywhere. Enables rebuild idempotency.

---

## Layout

```
atrain/shards/
  <author_hash>/            # 8-char blake2b from [[authors]] in atrain.toml
    YYYY/                   # optional date subdir for human organization
      <uuid>.jsonl.zst      # UUID v5 shard ID
atrain/atrain.index.jsonl
atrain/atrain.sessions.jsonl
```

The `author_hash` comes from `[[authors]]` in `atrain/atrain.toml`.

Since you're the only user, no migration of existing data is needed — shards will be rebuilt from scratch.

---

## Phase 0 — Wire `[author]` into git commits

- Fill `atrain/atrain.toml [[authors]]` with name/email/github
- Compute `hash = blake2b(name||email)[:8]` at seal time
- Use `-c user.name=… -c user.email=…` for git commits
- Commiter identity is available at seal time

---

## Phase 1 — Change shard ID to UUID v5

During seal, compute shard ID deterministically:

```rust
// New next_shard_id() in archive.rs:
pub fn next_shard_id(author_hash: &str, sessions: &[Session]) -> Result<String> {
    let mut payload = author_hash.to_string();
    for session in sessions {
        payload.push_str(&format!("{}:{}", session.id, session.source_root));
    }
    // Sort for determinism with multiple sessions
    let payload = if sessions.len() > 1 {
        let mut ids: Vec<String> = sessions.iter().map(|s| format!("{}:{}", s.id, s.source_root)).collect();
        ids.sort();
        ids.join("|")
    } else {
        format!("{}:{}", sessions[0].id, sessions[0].source_root)
    };
    
    let uuid = Uuid::new_v5(
        &atrain_namespace("atrain/shard"),
        payload.as_bytes(),
    );
    
    Ok(uuid.to_string())
}
```

Shard path: `atrain/shards/<author_hash>/YYYY/MM/<uuid>.jsonl.zst`

The `YYYY/MM` keeps human-readable organization; the UUID ensures determinism.

---

## Phase 2 — (Optional, future) Drop date sub‑dirs

If desired after experience, can remove `YYYY/MM/` since UUID v5 carries all determinism.

---

## Risks & mitigations

| Risk | Mitigation |
|------|-----------|
| **Shard ID changes break existing query DB** | Since you're rebuilding from scratch, the `.atrain/query.db` will be rebuilt on first `atrain query rebuild`. |
| **Inconsistent shard IDs across clones** | UUID v5 is deterministic — same author + same sessions → same ID everywhere. |
| **`atrain query rebuild` fails** | Run `atrain query rebuild` after sealing to re-project with new shard IDs. |

---

## Checklist

- [ ] Fill `atrain/atrain.toml [[authors]]` section
- [ ] Compute `blake2b(name||email)[:8]` hash for each author
- [ ] Change `next_shard_id()` in `crates/atrain-core/src/archive.rs` to UUID v5
- [ ] Update `write_shard()` call sites to pass author_hash + sessions
- [ ] Run `cargo build --release` to verify
- [ ] First seal will create shards with new UUID v5 IDs
- [ ] Run `atrain query rebuild` to re-project query DB

---

## Decision references

- **Decision 14**: shard organization with committer separation — UUID v5 shard IDs + top-level author hash directory.
- **Decision 15**: shard reorg analysis recorded as ADR in this file.

---

## When to revisit

- If multi-user committer separation issues appear in the wild.
- If UUID v5 pattern needs adjustment (name length, character set).