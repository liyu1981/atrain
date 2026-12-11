# Shard Reorg — UUID v5 shard IDs + committer-namespaced layout

**Status**: core change for v1 — shard IDs change from administrative
(`timestamp-machine8-sequence`) to deterministic UUID v5, and shard files move
into a top-level committer-hash directory.

Since this is a fresh archive (single user), existing shards can be rebuilt
from scratch — no data migration is required.

---

## 1. Why change shard IDs

| Current (administrative) | New (deterministic UUID v5) |
|---|---|
| `2026-12-10T01-04-55Z-a1b2c3d4-0001.jsonl.zst` | `a1b2c3d4-e5f6-7890-abcd-ef1234567890.jsonl.zst` |
| Varies across clones (machine8 + sequence differ) | Same author + same sessions → same ID everywhere |
| Time-ordered but not content-determined | Content-determined: author_hash + session set |
| No committer separation | Top-level `<author_hash>/` directory separates committers |

UUID v5 matches all other archive IDs (`source_id`, `session_id`, `message_id`,
`part_id`) which are already UUID v5 in `crates/atrain-core/src/ids.rs`.

## 2. New shard ID format

```
# Before:
2026-12-10T01-04-55Z-a1b2c3d4-0001.jsonl.zst

# After:
a1b2c3d4-e5f6-7890-abcd-ef1234567890.jsonl.zst
```

Derived from:

```
uuidv5("atrain/shard", "{author_hash}:{session_id_1}:{source_root_1}|{session_id_2}:{source_root_2}|...")
```

- `author_hash` = `blake2b(name || email)[:8]` (hex, lowercase), from `[[authors]]` in `atrain.toml`.
- Sessions sorted by `(session_id, source_root)` then joined with `|` for determinism.
- Same author + same sessions → identical UUID v5 everywhere, idempotent rebuilds.

## 3. New directory layout

```
atrain/
  shards/
    <author_hash>/                 # 8-char blake2b from [[authors]]
      YYYY/
        MM/
          <uuid-v5>.jsonl.zst      # UUID v5 shard ID
  atrain.index.jsonl               # unchanged (shard catalog)
  atrain.sessions.jsonl            # unchanged (session -> shard catalog)
```

Path is repo-relative, e.g. `atrain/shards/abcd1234/2026/12/a1b2c3d4-....jsonl.zst`.

The `YYYY/MM` date sub-dirs keep human-readable organization; the UUID v5
carries all determinism. Phase 2 (optional, post-v1) can drop the date sub-dirs.

## 4. Code changes required

All changes are in `crates/atrain-core/` unless noted.

### 4.1 `crates/atrain-core/src/config.rs` — add `[[authors]]`

Currently `[author]` is a single `AuthorSection` (name, email, github). The reorg needs
a list of authors so the seal can pick the committing author's hash.

Add:

```rust
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorsSection {
    #[serde(default)]
    pub authors: Vec<AuthorEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorEntry {
    pub name: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<String>,
}
```

And add `#[serde(default)] pub authors: AuthorsSection` to `Manifest`.

Add a helper on `Repo`:

```rust
/// blake2b(name || email)[:8], hex lowercase. Used as the shard directory prefix.
pub fn author_hash(&self, name: &str, email: &str) -> String {
    let mut hasher = blake2b::Blake2b::new(8);
    hasher.update(name.as_bytes());
    hasher.update(email.as_bytes());
    hasher.finalize().to_vec().iter().map(|b| format!("{b:02x}")).collect::<String>()
}
```

Add `blake2` (or `blake3`-based 8-byte truncation) to dependencies. The codebase
already uses `blake3` via `crate::util::blake3_hex`; reusing blake3 for the 8-char
hash keeps the dependency list unchanged:

```rust
pub fn author_hash(&self, name: &str, email: &str) -> String {
    crate::util::blake3_hex(format!("{name}|{email}").as_bytes()).get(..8).unwrap_or("00000000").to_string()
}
```

### 4.2 `crates/atrain-core/src/ids.rs` — add shard_id helper

Add alongside the existing UUID v5 functions:

```rust
/// `shard_id = uuidv5("atrain/shard", author_hash + ":" + sorted session specs)`.
pub fn shard_id(author_hash: &str, sessions: &[(String, String)]) -> Uuid {
    let mut specs: Vec<String> = sessions.iter().map(|(id, root)| format!("{id}:{root}")).collect();
    specs.sort();
    v5("atrain/shard", &format!("{author_hash}:{}", specs.join("|")))
}
```

The `atrain_namespace` helper already exists and is used by all other v5 IDs.

### 4.3 `crates/atrain-core/src/archive.rs` — `next_shard_id()` and shard path

#### `next_shard_id()` signature change

Current:

```rust
pub fn next_shard_id(repo: &Repo, created_at: i64) -> Result<String>
```

New:

```rust
pub fn next_shard_id(repo: &Repo, author_hash: &str, sessions: &[SessionFragment]) -> Result<String>
```

Implementation:

```rust
pub fn next_shard_id(repo: &Repo, author_hash: &str, fragments: &[SessionFragment]) -> Result<String> {
    let mut specs: Vec<(String, String)> = Vec::new();
    for frag in fragments {
        let session = frag.records.first().and_then(|r| match r {
            Record::Session(s) => Some((s.id.clone(), s.cwd.clone().unwrap_or_default())),
            _ => None,
        });
        if let Some((id, root)) = session {
            specs.push((id, root));
        }
    }
    specs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let uuid = ids::shard_id(author_hash, &specs);
    Ok(uuid.to_string())
}
```

Note: `SessionFragment` records start with the `session` record; `cwd` is used as the
`source_root` surrogate for the payload since `SessionRecord` has no `source_root` field.
If a better source-root field is added later, swap it in here.

#### Shard path construction in `build_and_compress()`

Current path:

```rust
// Path: <shard_dir>/YYYY/MM/<shard_id>.jsonl.zst
let ym = epoch_ms_to_rfc3339(created_at)?;
let date = &ym[..10];
let mut parts = date.split('-');
let year = parts.next().unwrap_or("0000");
let month = parts.nth(1).unwrap_or("00");
let dir = repo.shard_dir().join(year).join(month);
```

New path:

```rust
// Path: <shard_dir>/<author_hash>/YYYY/MM/<shard_id>.jsonl.zst
let ym = epoch_ms_to_rfc3339(created_at)?;
let date = &ym[..10];
let mut parts = date.split('-');
let year = parts.next().unwrap_or("0000");
let month = parts.nth(1).unwrap_or("00");
let dir = repo.shard_dir().join(author_hash).join(year).join(month);
```

`write_shard_inner()` must accept `author_hash: &str` and thread it through to
`next_shard_id()` and `build_and_compress()`.

#### `write_shard()` signature change

Current:

```rust
pub fn write_shard(repo: &Repo, fragments: &[SessionFragment]) -> Result<Vec<WrittenShard>>
```

New:

```rust
pub fn write_shard(repo: &Repo, author_hash: &str, fragments: &[SessionFragment]) -> Result<Vec<WrittenShard>>
```

All call sites (in `seal.rs`) pass `author_hash`.

### 4.4 `crates/atrain-core/src/seal.rs` — pass author_hash to write_shard

In `seal_staged_with_progress()`, the call to `archive::write_shard(repo, &shard.fragments)`
becomes:

```rust
let author_hash = repo.author_hash(&committer_name, &committer_email);
let written = archive::write_shard(repo, &author_hash, &shard.fragments)?;
```

Where `committer_name` / `committer_email` come from the git committer identity at seal
time (available via `git var GIT_AUTHOR_IDENT` / `GIT_COMMITTER_IDENT`, or passed via
`--author` / config). For v1, read from `[author]` in `atrain.toml` (single author) or from
environment `GIT_AUTHOR_NAME` / `GIT_AUTHOR_EMAIL`.

The committer identity must be resolved before sealing so the shard path is deterministic.

### 4.5 `crates/atrain-core/src/catalog.rs` — no schema change

`ShardIndexEntry.path` already stores the repo-relative shard path; it naturally becomes
`shards/<author_hash>/YYYY/MM/<uuid>.jsonl.zst`. No struct changes needed.

`find_session_shard()` and the merge/dedupe logic work on `shard_id` and `session_id`,
both unchanged.

## 5. Phase plan

### Phase 0 — Wire committer identity into seal

- [ ] Fill `[author]` in `atrain.toml` (name, email, github).
- [ ] Resolve committer name/email at seal time (from `[author]` or `GIT_AUTHOR_*` env).
- [ ] Add `Repo::author_hash(name, email)` helper in `config.rs`.
- [ ] Verify `cargo build --release` passes (no behavioral change yet).

### Phase 1 — UUID v5 shard IDs + author-hash directory

- [ ] Add `ids::shard_id(author_hash, sessions)` in `ids.rs`.
- [ ] Change `next_shard_id(repo, author_hash, fragments)` in `archive.rs` to return UUID v5.
- [ ] Change `write_shard(repo, author_hash, fragments)` signature; thread `author_hash` into `build_and_compress()`.
- [ ] Change shard path to `shards/<author_hash>/YYYY/MM/<uuid>.jsonl.zst`.
- [ ] Update `seal.rs` call sites to resolve `author_hash` and pass it to `write_shard`.
- [ ] Run `cargo build --release` and `cargo test` (archive + seal + catalog tests).
- [ ] First seal creates shards under `atrain/shards/<hash>/YYYY/MM/`.

### Phase 2 — Tests

- [ ] Unit test: `next_shard_id` is deterministic for the same author + sessions across "clones" (different repo roots, same author_hash + sessions → same UUID).
- [ ] Unit test: different author_hash or different sessions → different UUID.
- [ ] Unit test: shard path contains `<author_hash>/YYYY/MM/<uuid>.jsonl.zst`.
- [ ] Integration test: seal two sessions, read back via `read_shard`, verify catalog + session index resolve correctly.
- [ ] Update existing archive tests that assert `comps[2].len() == 4` (year) / `comps[3].len() == 2` (month) — the path now has an extra `<author_hash>` component before year/month.
- [ ] Run full test suite: `cargo test --workspace`.

### Phase 3 — (Optional, post-v1) Drop date sub-dirs

- [ ] If experience shows `YYYY/MM/` adds no value, change path to `shards/<author_hash>/<uuid>.jsonl.zst`.
- [ ] Old `YYYY/MM/` shards remain readable (path is just a string in the index).

## 6. Risks & mitigations

| Risk | Mitigation |
|---|---|
| Shard ID changes break existing query DB | Fresh archive; `atrain query rebuild` re-projects from new shard IDs. |
| Inconsistent shard IDs across clones | UUID v5 is deterministic: same author_hash + same sessions → same ID everywhere. |
| Committer identity unavailable at seal | Resolve from `[author]` in `atrain.toml`; fall back to `GIT_AUTHOR_NAME`/`GIT_AUTHOR_EMAIL`; fail with a clear error if neither is set. |
| `author_hash` collides between authors | 8-char blake3 truncation is a fingerprint, not a unique ID. Two authors could collide; if that happens, extend to 12–16 chars. Documented as a known limitation. |
| `atrain query rebuild` fails after reorg | Run rebuild after first new seal; the session catalog maps sessions to new shard paths. |

## 7. Checklist (Definition of Done)

- [ ] `[author]` filled in `atrain.toml`
- [ ] `Repo::author_hash()` implemented in `config.rs`
- [ ] `ids::shard_id()` implemented in `ids.rs`
- [ ] `next_shard_id()` returns UUID v5 in `archive.rs`
- [ ] `write_shard()` accepts `author_hash`; path is `shards/<author_hash>/YYYY/MM/<uuid>.jsonl.zst`
- [ ] `seal_staged_with_progress()` resolves committer identity and passes `author_hash`
- [ ] `cargo build --release` passes
- [ ] `cargo test --workspace` passes
- [ ] First seal produces shards under `atrain/shards/<8-hex>/YYYY/MM/<uuid>.jsonl.zst`
- [ ] `atrain query rebuild` re-projects successfully against new shard IDs

## 8. Decision references

- **Decision 14** (doc/decisions.md): shard organization with committer separation — UUID v5 shard IDs + top-level author hash directory.
- **Decision 15** (doc/decisions.md): shard reorg analysis recorded as ADR in this file.
