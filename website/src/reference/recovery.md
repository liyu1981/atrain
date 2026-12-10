# Recovery and troubleshooting

The archive is append-only and operations are idempotent. Most failures fall into a few
categories: local state, the disposable query database, a damaged shard, or Git/LFS
preconditions.

## Quick diagnosis

```bash
atrain status
atrain doctor
atrain verify
atrain git check
```

| Command | Answers |
|---|---|
| `status` | Is staging/sealing healthy? Is the query DB stale? |
| `doctor` | Is local state present and consistent with the manifest/catalogs? |
| `verify` | Do shard bytes match the catalogs? |
| `git check` | Are LFS, shard caps, lock, and `.gitignore` okay? |

## Common problems

### `no atrain.toml at ... (run atrain init)`

You are in a directory that is not an initialized archive. Run `atrain init` in the
repository root, or pass `--repo /path/to/archive`.

### `not inside a git worktree; pass --repo <path>`

The default repo root is the current Git worktree root. Either run from inside the
repository or pass `--repo`. `atrain init --repo <path>` can initialize a directory
that is not yet a Git repository, but Git operations still need one.

### Ambiguous or unknown session prefix

```text
3 sessions match 8142; be more specific
```

Pass a longer prefix. For an unknown ID, check `atrain ls` and the session catalog.

### Search fails with `no such column: ...`

FTS5 parsed part of your query as an expression. Quote punctuation:

```bash
atrain search '"SYNTH-UNIQUE"'
atrain search '"2026-11-01"'
```

### Query database is corrupt or stale

The query database is derived. Delete and rebuild:

```bash
rm -f .atrain/query.db .atrain/query.db-wal .atrain/query.db-shm
atrain query rebuild
```

No archive data is lost. If the rebuild fails, run `atrain verify` to check the shards.

### Shard fails verification

```bash
atrain verify
```

If a shard is truncated, corrupt, or missing:

```bash
atrain repair
```

`repair` drops the bad shard and its catalog lines, then rebuilds the query database.
It reports exactly what was removed. Good shards and media packs are untouched. **Data
in the removed shard is lost unless you have a backup** (for example, another clone or
a Git LFS copy).

### Preflight fails

`atrain git check` reports the specific failure. Typical fixes:

- **LFS not tracking shards** — run `atrain init --git-lfs`, or add the patterns to
  `.gitattributes`.
- **Shard over the hard cap** — inspect `atrain stats`; the seal logic should prevent
  this, but a manually added file can trip it. Remove the offending object.
- **Lock held** — another atrain process is writing. Wait for it to finish; stale locks
  are under `.atrain/locks/`.
- **`.gitignore` missing `/.atrain/`** — re-add it (or run `atrain init`, which appends
  the entries).

### `git lfs` is not installed

Local init, staging, sealing, and browsing work without LFS. Pushing shards does not.
Install Git LFS and run:

```bash
git lfs install
git lfs track '/shards/**/*.jsonl.zst'
git lfs track '/media/**/*.pack.zst'
```

### Clone has LFS pointer files instead of shards

If the clone was made with `GIT_LFS_SKIP_SMUDGE=1`, shards are pointers. Fetch them:

```bash
git lfs pull
```

### A scan finds nothing

- Confirm the source root exists and contains `.jsonl` session files.
- Check `[sources.pi].enabled` and `root` in `atrain.toml`.
- Run `atrain doctor` and `atrain status`.
- Remember that unchanged files are skipped by design; a fully scanned source is a
  no-op.

### Seal aborted (exit code 5)

A safety rail tripped: a shard would exceed the hard cap or the commit would exceed the
absolute maximum. Inspect `atrain seal --dry-run` and `atrain stats`, then reduce the
batch (`atrain seal --max-sessions N`) or adjust `[seal]` limits deliberately.

## Rebuilding local state

Local state is disposable except for staging, which can be regenerated from sources:

```bash
rm -rf .atrain
atrain init
atrain git save     # re-scan and re-stage
atrain query rebuild
```

This does not touch committed shards or catalogs. Annotations are in
`annotations.jsonl`, so they survive.

## Backups

- **Committed archive** — clone/push the repository, including LFS objects.
- **Catalogs and annotations** — plain Git files.
- **Local staging/query DB** — optional and rebuildable. If you back them up, treat
  them as sensitive; they may contain unredacted data from a failed scan.

## Getting help

Include the following in a bug report:

```bash
atrain --version
atrain status --json
atrain doctor --json
atrain verify --json
```

Redact any paths or session content you do not want to share.

Next: [Development](../project/development.md).
