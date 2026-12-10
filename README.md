# atrain — Agent Trajectory Index

A durable, queryable archive of local agent session histories (pi, pi-in-go/PiG,
opencode). Sessions are normalized into canonical records, sealed into immutable
zstd-compressed shards committed to Git + Git LFS, and projected into a disposable
local SQLite query DB for browsing and search.

**Status: early development (Phase 0/1).** The design is settled; see the docs
below before contributing.

## Documentation

- [`doc/plan.md`](doc/plan.md) — architecture, data model, storage decisions.
- [`doc/execution-plan.md`](doc/execution-plan.md) — phases, tasks, gates.
- [`doc/decisions.md`](doc/decisions.md) — locked v1 decisions and deferred items.
- [`doc/research-notes.md`](doc/research-notes.md) — observed source formats and measurements.

## Repository layout

```
crates/atrain-core/   # archive, staging, query, adapters, ingest, redaction, git
crates/atrain-cli/    # `atrain` binary
crates/atrain-tui/    # ratatui application
atrain.toml           # committed archive manifest (template)
fixtures/             # anonymized/synthetic test inputs
.atrain/              # local-only state (gitignored): staging, query DB, locks, logs
```

## Building

```sh
cargo build
cargo test
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

If this repository grows archive data tracked by Git LFS, clone with LFS smudge
disabled for code-only builds:

```sh
GIT_LFS_SKIP_SMUDGE=1 git clone <url>
```

## License

MIT — see [LICENSE](LICENSE). Author metadata placeholders in `atrain.toml`
must be filled before publishing.