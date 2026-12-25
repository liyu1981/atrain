# Plan: Cursor (Grok Build) and GitHub Copilot experimental sources

Status: **experimental, implemented from research — NOT observed.** Both
sources ship behind an explicit `experimental = true` manifest flag and are
never read otherwise. This document records what we believe the on-disk
formats are, what remains unverified, and the observation gate that must run
before either source is promoted out of experimental.

## 0. Why experimental

Neither tool is installed on the dev machine and no session samples from real
installs were available during implementation (same situation Claude Code was
in when it first landed; see `claude-codex-antigravity-plan.md` §1.3). The
parsers are deliberately lenient: unknown line types and blocks degrade to
warnings, never crashes.

## 1. Assumed source formats (from research, unverified)

### 1.1 Cursor / Grok Build

- Cursor was renamed to Grok Build; the newer agent stores transcripts per
  project under `~/.cursor/projects/<path-slug>/…/<session-uuid>.jsonl`, a
  Claude-Code-like layout (path slug = absolute project path with separators
  replaced by `-`).
- The older Cursor generation kept chats in VS-Code-style SQLite
  (`state.vscdb` → `cursorDiskKV` → `composerData:`/`bubbleId:` blobs). That
  store is **not** supported; only the JSONL transcript layout is.
- atrain discovers every `*.jsonl` under the root and parses it with the
  Claude-compatible parser (`ClaudeParser::with_kind(SourceKind::Cursor)`).

### 1.2 GitHub Copilot

- Target surface: the **Copilot CLI** store at `~/.copilot`. A real install on
  the dev machine contained only `config.json`, `logs/`, and `ide/` — no
  session files — so the session layout is assumed to be JSONL discovered
  recursively under the root (logs are `.log` and never match).
- The **VS Code / IDE Copilot Chat** surface (`workspaceStorage/<hash>/…`,
  SQLite/JSON) is out of scope for this change.

Both are parsed with `ClaudeParser::with_kind(...)`; anything that is not
Claude-compatible JSONL yields an empty fragment plus warnings, and a file
with no session id fails that file only (the scan continues).

## 2. Experimental gate

- `SourceSet` gains `cursor` and `copilot` as `ExperimentalSourceToggle`
  (`enabled` default true, `experimental` default **false**, `root`,
  `extra_roots`).
- `adapter::from_sources` builds the adapters only when
  `enabled && experimental`.
- `atrain setup update-sources` registers detected stores with
  `experimental = false` and prints a hint; the user opts in by flipping the
  flag. `atrain register` does not add them.

Example manifest:

```toml
[sources.<hash>.cursor]
enabled = true
experimental = true
root = "~/.cursor/projects"

[sources.<hash>.copilot]
enabled = true
experimental = true
root = "~/.copilot"
```

## 3. Implementation

- `SourceKind::Cursor` (`"cursor"`), `SourceKind::Copilot` (`"copilot"`).
- `ClaudeAdapter` generalized with a `kind` field (PiAdapter precedent);
  `ClaudeParser::with_kind` records the source kind on sessions.
- Default roots: `~/.cursor/projects`, `~/.copilot`.
- CLI: `ADAPTER_STORES` and `source_kind_registered` know both kinds;
  `update-sources` writes/prints the experimental hint.
- Fixtures: `fixtures/cursor/`, `fixtures/copilot/` — synthetic
  Claude-compatible JSONL (see `fixtures/README.md`).

## 4. Observation gate (required before promotion)

1. Install each tool, create at least one real session, and diff its store
   directory before/after.
2. Record the observed layout and field names here (§1), replacing the
   assumptions; commit anonymized samples as new fixtures.
3. If the real format diverges from Claude-compatible JSONL, implement a
   dedicated parser module (opencode-style) instead of reusing
   `ClaudeParser`.
4. Only then: drop the `experimental` requirement (or keep the flag as a
   compatibility alias) and list the sources in docs/FAQ.

## 5. Risks

- **Format drift**: both tools ship frequently; lenient parsing plus the
  warning channel is the mitigation until observed.
- **Copilot CLI store unknown**: the `~/.copilot` assumption may be entirely
  wrong; the gate must confirm sessions are even stored there.
- **Cursor legacy stores**: users on the older SQLite format get nothing;
  supporting `state.vscdb` is future work.