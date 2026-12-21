[![View Agentic Trajectory Atrain](https://img.shields.io/badge/View%20Agentic%20Trajectory-Atrain-4f7cff?style=for-the-badge)](https://liyu1981.github.io/atrain/app/r?repo=github.com/liyu1981/atrain&ref=HEAD)

# atrain — Agentic Trajectory Information

A durable, queryable archive of local agent session histories from pi,
pi-in-go/PiG, Codex CLI, Antigravity, Claude Code, and DeepSeek Harness. Sessions
are normalized into canonical records, sealed into immutable
zstd-compressed shards committed to Git + Git LFS, and projected into a disposable
local SQLite query DB for browsing and search.

**Status: early development (Phase 0/1).** The design is settled; see the docs
below before contributing. Development notes (layout, building, phase history,
archive format spec, recovery runbook) live in [DEV.md](DEV.md).


## Install

Run it without installing (the npm wrapper downloads the release binary for
your platform on install):

```
npx @liyu1981/atrain --version
```

One-line install of the latest release binary.

Linux/macOS:

```
curl -fsSL https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.sh | bash
```

Windows (PowerShell):

```
irm https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.ps1 | iex
```

Or build from source:

```
cargo install --git https://github.com/liyu1981/atrain atrain-cli
```

## Quick start

```sh
atrain init                    # create atrain.toml, catalogs, and .atrain/ local state
atrain stage                   # stage configured sources into staging (incremental)
atrain seal                    # seal staged sessions into immutable shards + catalogs
atrain commit -m "atrain: seal"  # commit pending shards/catalogs (LFS-aware)
git push                       # plain git; LFS objects upload via the pre-push hook
```

Browse what you archived with `atrain tui`, the [web
viewer](https://liyu1981.github.io/atrain/app/), or the query commands below.
Every command accepts `--json` (stable `{ok, command, data, warnings, errors}`
envelope on stdout), `--repo <path>`, and `--quiet`. Exit codes: 0 success,
1 runtime/IO, 2 usage/config, 3 integrity, 4 git/LFS, 5 seal aborted.

## CLI reference

The daily flow lives at the top level; local `.atrain` state maintenance lives
under `cache`; sealed-archive reads and integrity checks live under `archive`.

```
init [--git-lfs]              create manifest, catalogs, .gitignore, .gitattributes
stage [--author-hash HASH]    stage configured sources into staging
seal [--max-sessions N] [--dry-run]
                              seal staged sessions into shards + catalogs
compact [--dry-run]           merge all shards into one big shard (doctor
                              suggests it when the shard layout degrades)
commit [-m MSG]               commit pending shards/catalogs (LFS-aware;
                              no -m ⇒ git opens the editor)
status                        staging/seal/query-db health (JSON: status::snapshot)
doctor [--fix]                check and repair repo-local state (JSON: doctor::run)

cache cursors [--path SUBSTR] reset stage cursors for a full re-stage
cache rebuild                 rebuild .atrain/query.db from all shards

archive ls [--source|--project|--model|--since|--until|--title|--sort|--limit|--offset]
                              list sealed sessions (SQL filters, nothing in memory)
archive search <query> [--limit|--offset|--source|--session|--role|--kind]
                              FTS5 search over part text + tool names
archive show <session-id> [--format text|json]
                              render one session timeline
archive stats                 shard/session/record/storage + rollups (JSON: stats::snapshot)
archive export <session-prefix> [--format md|json|jsonl] [--canonical] [--out file]
                              export a session or filtered set
archive annotate <session> [--tag T|--note N]     append a tag/note (annotations.jsonl)
archive annotations [--session|--kind|--value]     list annotations
archive diff <a> <b>          structural turn/tool comparison of two sessions
archive verify                re-hash every indexed shard against the catalogs
archive repair                drop corrupt/missing shards, rebuild query DB

skill                         print the embedded agent skill (SKILL.md)
git check                     preflight: lock, git, LFS, shard caps, gitignore
git hook-install              pre-commit (blocks on failed check) + pre-push (warns)
git hook-uninstall            remove atrain-managed hooks (never user hooks)
```

TUI: `atrain tui --repo <path>` — `?` shows the full keymap.

## Privacy notes

- Redaction is **on by default** for all adapters: message text, thinking,
  tool arguments, and tool output pass through typed redaction
  (`«redacted:kind»`) before storage. `with_redaction(false)` is an explicit
  audit escape hatch.
- Credential/account tables are never read from opencode (only allowlisted
  tables: sessions, messages, parts).
- No adapter reads credential stores (`~/.codex/auth.json`, Claude or
  Antigravity tokens); codex/antigravity/claude-code sessions are scanned
  with the same redaction as pi/PiG.
- Cost is stored as a decimal string, never a float (`CAST(... AS REAL)` only
  for display rollups).
- `.atrain/` (staging, query DB, locks, logs, cache) is gitignored and never
  committed; it never leaves the local machine.
- Media blobs live in separate zstd packs (never inline/base64 in records);
  duplicate blobs are stored once by `blake3(content)` hash.
- The TUI never pushes to Git; every mutating operation (seal/save/verify/
  rebuild/prune) requires explicit `y` confirmation.

## Documentation

- [Documentation site](https://liyu1981.github.io/atrain/) — user guide, CLI
  reference, and walkthroughs (static HTML in [`website/`](website/); published
  to GitHub Pages on every push).
- [Agent skill](https://liyu1981.github.io/atrain/skills/atrain/SKILL.md) /
  [`llms.txt`](https://liyu1981.github.io/atrain/llms.txt) — instructions for
  agents operating the CLI (also embedded in the binary: `atrain skill`).
- [DEV.md](DEV.md) — development guide: repository layout, building, phase
  history, archive format spec, recovery runbook.

## License

MIT — see [LICENSE](LICENSE). Author metadata placeholders in `atrain.toml`
must be filled before publishing.
