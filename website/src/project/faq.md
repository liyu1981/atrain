# FAQ

### What is atrain?

A durable, queryable archive of local agent session histories. It normalizes sessions
from agent tools into canonical records, seals them into immutable compressed shards,
stores them in Git + Git LFS, and projects them into a disposable SQLite database for
listing, search, and browsing.

### Does atrain replace pi / PiG / opencode?

No. It reads their session data; it does not run agents or replay sessions. The agents
keep their own histories, and atrain archives a normalized copy.

### Where is my data stored?

- **Archive** — in the Git repository you initialize: `shards/`, `media/`, and the
  JSONL catalogs.
- **Local state** — under `.atrain/` in the same repository: staging, query database,
  cache, locks, logs. Never committed.

### Does atrain upload my sessions anywhere?

Only when you run a Git push (`atrain git sync` or `atrain git save --push`) to the
remote you configured. There is no atrain server and no telemetry.

### Can I use atrain without Git?

You can initialize with `--repo`, stage synthetics, seal, and browse locally. Git is
required for the sync/commit workflow and for cloning an existing archive. The archive
format itself is plain files, so you can back it up without Git if you prefer.

### Can two machines write to the same archive?

No. The design is **single writer**. One machine or cron job pushes; other machines can
clone and read. Concurrent writers can conflict, and shards are immutable, so recovery
is awkward. If you need multi-writer sync, this is not the tool for that.

### Which sources are supported?

The scan pipeline currently reads the **pi** source root (`[sources.pi]`). PiG uses the
same JSONL format and adapters exist in core, but the CLI scan loop does not yet walk
`[sources.pig]`. opencode support exists in core but is not yet wired into the CLI scan.
See [Scanning real sessions](../guide/ingest.md) for the current status.

### Why is there no `atrain ingest` command?

Scanning is currently part of `atrain git save` and the TUI's **Scan** action. The core
pipeline is available as a library function; a dedicated CLI subcommand may land as the
source adapters are wired up.

### Does redaction guarantee no secrets are stored?

No. Redaction is pattern-based and best-effort. It catches common token formats but not
everything, and it does not scrub binary media. Use a private repository and review
before publishing. See [Privacy and redaction](../reference/privacy.md).

### Can I delete `.atrain/`?

Yes, with caveats. `.atrain/query.db` is always disposable and rebuildable. Staging is
disposable but requires a re-scan to regenerate. Locks, logs, and caches are
disposable. Do not delete `.atrain/` while a scan or seal is running.

### How big will the archive get?

It depends on how much you talk to agents. Shards are zstd-compressed; `atrain stats`
reports the compression ratio and `projected_lfs_bytes` for current staging. Watch Git
LFS storage and bandwidth quotas. A 256 MiB uncompressed shard target and 64 MiB
compressed soft target keep individual objects manageable.

### Why is the query database not committed?

It is a derived projection. Committing SQLite would create binary merge conflicts,
duplicate data, and a second source of truth. Shards are the source of truth; the query
database is rebuilt on demand.

### Can I browse the archive in a web browser?

Not today. atrain is a CLI and TUI. A hosted web UI is explicitly out of scope for v1;
this site documents the tool, it does not serve archive data.

### How do I start over?

For a scratch archive:

```bash
rm -rf /tmp/atrain-demo
```

For a real archive, do **not** delete committed shards casually. To reset only local
state:

```bash
rm -rf .atrain
atrain init
atrain git save
atrain query rebuild
```

### What is the license?

MIT. See the `LICENSE` file in the repository.

### Where do I report bugs?

Open an issue at <https://github.com/liyu1981/atrain>. Include the output of
`atrain --version`, `atrain status --json`, and `atrain doctor --json`, with paths and
content redacted as needed.
