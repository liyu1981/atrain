# Git automation

The archive is designed for a **single writer** — one machine, one cron job, or one
person — pushing to a Git remote. Git is the synchronization mechanism; there is no
sync server and no real-time multi-writer merge.

## The commands

| Command | What it does |
|---|---|
| `atrain git save` | Scan the configured pi source → seal staged sessions → commit shards/catalogs locally |
| `atrain git save --push` | Same, then push to the configured remote |
| `atrain git sync` | Fetch + rebase pull, then push committed changes |
| `atrain git commit` | Commit pending shards/catalogs without scanning or sealing |
| `atrain git check` | Preflight: lock, Git state, LFS tracking, shard caps, `.gitignore` |
| `atrain git hook-install` | Install atrain-managed `pre-commit` and `pre-push` hooks |
| `atrain git hook-uninstall` | Remove only atrain-managed hooks, never user hooks |

A `save` with nothing new is a no-op: no seal, no commit, no LFS upload.

## Typical loop

```bash
# On the writer machine
atrain git save
atrain git sync
```

Or in one step:

```bash
atrain git save --push
```

`save --push` commits and pushes; it does not pull first. If the remote may have
changed, run `atrain git sync` (which pulls with rebase before pushing) or use
`save` followed by `sync`.

## Cron example

Run the writer every six hours:

```cron
0 */6 * * * cd /home/me/atrain && { /home/me/.cargo/bin/atrain git save --quiet && /home/me/.cargo/bin/atrain git sync --quiet; } >> /home/me/.local/state/atrain-cron.log 2>&1
```

Keep the log outside the archive repository, or add it to `.gitignore`. The repository
CI includes a `cron-save-sync` job that exercises this loop against a scratch repo and
a `file://` remote, with no network access.

## Preflight checks

Before mutating the archive, atrain checks:

- the single-writer lock is available;
- Git is available and the working tree is in a usable state;
- shard sizes are under the configured caps;
- Git LFS tracks the shard and media patterns;
- `.gitignore` excludes local state.

Run it explicitly:

```bash
atrain git check
```

A failing check exits non-zero and prints the reason. Fix the reported issue, then
re-run. `atrain git save` runs the same checks before committing.

## Hooks

```bash
atrain git hook-install
```

Installs:

- **pre-commit** — blocks the commit if the atrain preflight fails;
- **pre-push** — warns about archive state before a push.

Hooks are marked with a comment so `atrain git hook-uninstall` can remove only
atrain-managed hooks. Existing user hooks are left alone.

## Git LFS

Sealed shards and media packs are stored in Git LFS. `atrain init --git-lfs` runs
`git lfs install` and tracks:

```text
/shards/**/*.jsonl.zst
/media/**/*.pack.zst
```

Catalogs and annotations stay in plain Git. The recommended hosting layout is LFS in
the **same repository** as the code and catalogs.

Free GitHub LFS quotas are small (storage and monthly bandwidth). Watch growth with:

```bash
atrain stats
```

`projected_lfs_bytes` estimates what sealing the current staging would add. If the
archive approaches the quota, prune local caches, use a paid LFS pack, or move the
archive to a remote with larger LFS limits.

> Do not rewrite or force-push archive history. Shards are immutable and other clones
> may already have fetched them.

## What is committed

| Path | Tracked by | Committed |
|---|---|---|
| `atrain.toml` | Git | Yes |
| `atrain.index.jsonl` | Git | Yes |
| `atrain.sessions.jsonl` | Git | Yes |
| `annotations.jsonl` | Git | Yes |
| `media.index.jsonl` | Git | Yes |
| `shards/**/*.zst` | Git LFS | Yes |
| `media/**/*.pack.zst` | Git LFS | Yes |
| `.atrain/` | — | Never (gitignored) |
| `.gitattributes` | Git | Yes |

Next: [Configuration](configuration.md).
