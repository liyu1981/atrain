<div class="hero">
  <p class="hero-kicker">Agent Trajectory Index</p>
  <h1 class="hero-title">Keep every agent session.<br>Find it again in seconds.</h1>
  <p class="hero-lede">
    <strong>atrain</strong> turns local agent session histories into a durable, queryable
    archive: normalized records, immutable zstd shards, Git + Git LFS storage, and a
    disposable SQLite index for browsing and full-text search.
  </p>
  <div class="hero-actions">
    <a class="btn btn-primary" href="getting-started/quickstart.html">Quick start</a>
    <a class="btn" href="getting-started/installation.html">Install atrain</a>
    <a class="btn" href="https://github.com/liyu1981/atrain">View on GitHub</a>
  </div>
</div>

<div class="cards">
  <div class="card">
    <h3>Archive, don't hoard</h3>
    <p>
      Sessions are normalized into canonical records, sealed into immutable shards,
      and committed with Git + Git LFS. The archive is append-only and easy to back up.
    </p>
  </div>
  <div class="card">
    <h3>Query locally</h3>
    <p>
      A disposable SQLite projection gives you fast listing, filters, FTS5 search,
      rollups, and session timelines. Delete it any time and rebuild from shards.
    </p>
  </div>
  <div class="card">
    <h3>Private by default</h3>
    <p>
      Secrets are redacted before storage. Credential stores are never read.
      Local staging, caches, and the query database stay out of Git.
    </p>
  </div>
  <div class="card">
    <h3>Automate with cron</h3>
    <p>
      <code>atrain git save</code> scans, seals, and commits in one step.
      <code>atrain git sync</code> pushes. A no-op run produces no commit.
    </p>
  </div>
</div>

## Try it in a scratch repository

```bash
cargo install --path crates/atrain-cli   # or: cargo build --release
mkdir /tmp/atrain-demo && cd /tmp/atrain-demo
git init

atrain init
atrain stage-synthetics --sessions 3     # demo data; no real sessions touched
atrain seal
atrain query rebuild
atrain ls
atrain tui
```

New to the model? Read [Core concepts](getting-started/concepts.md) first, then follow
the [Quick start](getting-started/quickstart.md) end to end.

> **Status:** atrain is under active development. The CLI, archive format, and query
> layer are usable today; source coverage is expanding. See the
> [FAQ](project/faq.md) for the current limits.

## Where to go next

- **I want to archive my real sessions** → [Scanning real sessions](guide/ingest.md)
- **I want to search and browse** → [Browsing and filtering](guide/browse.md),
  [Searching](guide/search.md), [Terminal UI](guide/tui.md)
- **I want to automate backups** → [Git automation](guide/git-automation.md)
- **I want the exact command surface** → [CLI reference](reference/cli.md)
