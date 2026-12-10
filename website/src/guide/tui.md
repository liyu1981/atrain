# Terminal UI

`atrain tui` is a ratatui browser and control surface over the same core services as
the CLI. It reads the query layer for browsing and gates every archive write behind an
explicit `y/N` confirmation. **The TUI never pushes to Git.**

```bash
atrain tui
atrain tui --repo /path/to/archive
atrain tui --no-color       # also honours NO_COLOR
atrain tui --print-keys     # print the keymap and exit; no TTY needed
```

## Views

| Key | View | What it does |
|---|---|---|
| `d` / `1` | Dashboard | Staging and query sizes, counts, seal trigger, health warnings |
| `s` / `2` | Sessions | SQL-composed filters, fuzzy filter, sort/source cycling, paging |
| `f` / `3` | Search | FTS5 query with snippets; jump to the matching message |
| `a` / `4` | Scan / Seal / Save | The three mutating operations, each confirm-gated |
| `t` / `5` | Stats & budget | Rollups by source/model/tool, compression, projected LFS growth |
| `m` / `6` | Maintenance | Doctor, shard verify, query rebuild, cache prune, media/LFS state |

`Enter` from the session list opens the detail view. `q` goes back or quits from the
dashboard; `Ctrl-C` quits from anywhere. `r` refreshes the current view. `?` toggles
the in-app help overlay.

## Keymap

The complete keymap, also printed by `atrain tui --print-keys`:

```text
?            toggle this help overlay
q / Esc      quit (from dashboard) or go back
Ctrl-C       quit from anywhere
1 / d        dashboard view
2 / s        session list
3 / f        search
4 / a        scan / seal / save
5 / t        stats & budget
6 / m        maintenance
r            refresh current view
(sessions)   / filter · j/k or ↑/↓ move · n/p pages
(sessions)   o cycle sort · c cycle source · Enter open
(detail)     j/k move · space expand · c canonical · n/p pages
(search)     / edit query · Enter run · j/k select · Enter jump
(actions)    j/k select · Enter ask y/N (never pushes)
(maint)      j/k select · Enter ask y/N (verify/rebuild/prune/doctor)
y / n        answer a confirmation prompt
```

## Sessions view

- `/` opens a client-side fuzzy filter over the loaded rows.
- `j`/`k` or arrows move; `n`/`p` page.
- `o` cycles sort order (`started_desc`, `started_asc`, `title_asc`).
- `c` cycles source (`all`, `pi`, `pig`, `opencode`, ...).
- `Enter` opens the detail view.

## Session detail

The timeline is virtualized: one page of messages at a time, with parts loaded lazily
per message. `space` expands or collapses the selected message, `c` opens the canonical
record inspector, and `n`/`p` page through messages.

## Search view

Type a query and press `Enter`. Results show snippets; `j`/`k` select and `Enter` jumps
to the exact message row in the detail view. FTS5 syntax applies, including quoted
phrases and `"*"` for everything.

## Scan / Seal / Save

The actions view reports staged and sealed byte counts and offers:

- **Scan** — discover and stage changed source sessions.
- **Seal** — pack staged sessions into shards.
- **Save** — seal and commit locally.

Each operation asks `y/N` first. Save commits locally; it does not push. Run
`atrain git sync` from a shell (or cron) to publish.

## Maintenance

Doctor checks, shard verification, query rebuild, cache prune, and media/LFS state are
available here. Every operation is confirm-gated and reports its result in the view.

## Colors and terminals

`NO_COLOR=1` or `--no-color` suppresses styling. The TUI restores raw mode and leaves
the alternate screen on exit, including on errors, so your terminal is not left in a
broken state.

Next: [Tags, notes, and diffs](annotations.md).
