---
name: atrain
description: >
  Record, query, and ship agent session trajectories with the atrain CLI
  (Agentic Trajectory Information). Use when an agent should archive its own session
  history (stage/seal/commit), look up past sessions (ls/search/show/diff), or
  maintain an atrain archive repository (status/doctor/verify/query/repair).
---

# atrain — Agentic Trajectory Information

atrain turns local agent session histories (pi, pig, opencode, codex,
antigravity, claude-code, deepseek-harness stores) into a
durable, queryable archive: immutable zstd-compressed shards in Git (optionally
Git LFS), JSONL catalogs, and a disposable local SQLite query DB. Sessions are
never modified; the archive is append-only and single-writer.

Docs: https://liyu1981.github.io/atrain/docs/ · Source:
https://github.com/liyu1981/atrain

## When to use this skill

- **Archive your trajectory**: after (or during) a work session, `stage` +
  `seal` + `atrain commit` to publish it into the project's archive.
- **Look things up**: the `archive` commands — `archive ls`, `archive search`,
  `archive show`, `archive diff`, `archive stats`, `archive export` — over the
  query DB (fast, local, read-only).
- **Maintain the archive**: `status`, `doctor`, `cache rebuild`,
  `archive verify`, `archive repair`, `cache cursors`, `compact`
  (merges many small shards into one; `doctor` suggests it), and
  `setup update-sources` (adds adapter folders found on this machine;
  `--clean-not-found` drops vanished ones).

## Install

One-line install of the latest release binary — Linux/macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.sh | bash
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.ps1 | iex
```

Or the npm wrapper (downloads the release binary on install):

```sh
npx @liyu1981/atrain --version
```

Or from source:

```sh
cargo install --git https://github.com/liyu1981/atrain atrain-cli
```

Verify with `atrain --version`. Every command accepts `--repo <ROOT>` (default:
current git worktree root), `--json` (stable JSON envelope on stdout), and
`--quiet`. The canonical copy of this skill is embedded in the binary:
`atrain skill` prints it to stdout (e.g.
`atrain skill > ~/.pig/skills/atrain/SKILL.md`).

## Archive an agent session (the core loop)

Run inside the archive repository (a repo with `atrain/atrain.toml`; create one
with `atrain init` if needed).

```sh
atrain stage    # stage new/changed sessions from configured sources
atrain seal     # seal staged sessions into immutable shards + append catalogs (+ refresh atrain/links)
atrain commit -m "seal session …"   # LFS-aware commit of shards/catalogs/links
```

Notes:

- `stage` is incremental (cursors in repo-local state); re-running only picks up
  new/changed session files. The live session file is copied as-is, so sealing
  mid-session captures everything up to that point.
- `seal --dry-run` plans without writing; `--max-sessions N` caps a run.
- Author identity: default is the current git user; `--author-hash <8-char>`
  selects a configured `[sources.<hash>.*]` block (see `atrain setup register`).
- After sealing, the query DB is stale until `atrain cache rebuild` (or
  `atrain sync`); `atrain status` warns when they disagree.
- `atrain git hook-install` adds pre-commit/pre-push hooks that block on a
  failed archive check.
- **Always pass `-m` to `atrain commit`** when you are an agent or otherwise
  running non-interactively: without a message, git opens `$EDITOR`, which
  blocks forever in a terminal-less shell. The hang looks like a slow commit;
  it is not.

## Query the archive

```sh
atrain status                        # staged vs sealed, catalogs, DB health
atrain archive ls --limit 20 --source pig   # sessions; filters: --source --project
                                    # --model --since/--until --title --sort
atrain archive search "error message"       # FTS5 over part text + tool names
                                    # (also: --source --session --role --kind)
atrain archive show <session-id-or-prefix>  # one session timeline
atrain archive stats                        # shards/sessions/messages/parts/storage
atrain archive diff <A> <B>                 # compare turn/tool structure
atrain archive export <id> --format jsonl --canonical --out session.jsonl
atrain archive annotate --session <id> --kind tag --value reviewed
atrain archive annotations --session <id>
```

Machine-readable output: add `--json` to any command for the stable envelope
(`{"ok": …, "data": …, "warnings": …}` style; see the
[JSON/exit-codes docs](https://liyu1981.github.io/atrain/docs/json-output-and-exit-codes.html)).
Prefer `--json` when parsing in scripts.

## Health and repair

```sh
atrain doctor --fix   # repo-local state + manifest/catalog drift + shard-layout report
atrain compact        # merge all shards into one when doctor suggests it
atrain setup update-sources   # add adapter stores found on this machine
atrain archive verify         # hash-check every indexed shard against catalogs
atrain cache rebuild  # rebuild the SQLite DB from all shards
atrain archive repair         # drop corrupt/missing shards, rebuild DB
atrain cache cursors        # reset stage cursors for a full re-stage
```

## Rules for agents

1. **Never edit shards or catalogs by hand** — they are immutable, hash-chained
   inputs; use `seal`/`annotate`/`git` subcommands.
2. **One writer at a time.** Pull before `stage`/`seal`, and `atrain commit -m …`
   (not plain `git commit`) for archive paths so LFS rules apply — the `-m`
   message is mandatory in non-interactive use.
3. **Privacy**: sessions may contain secrets; the archive is redaction-aware but
   review before publishing to a public repo (see the privacy docs).
4. Use `--json` + exit codes for automation; treat non-zero exit as failure and
   read stderr.