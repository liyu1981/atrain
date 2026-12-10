# Quick start

This walkthrough creates a throwaway archive, fills it with deterministic demo data,
and browses the result. It does not read any of your real agent sessions.

## 1. Create an archive repository

The archive lives in a Git repository. atrain can use an existing repository or a new
one; `init` creates the committed manifest, catalogs, `.gitignore`, and
`.gitattributes`, plus local-only state under `.atrain/`.

```bash
mkdir /tmp/atrain-demo
cd /tmp/atrain-demo
git init

atrain init
```

You should see output like:

```text
initialized atrain archive at /tmp/atrain-demo
  created atrain.toml
  created .gitignore entries
  created .gitattributes
  created atrain.index.jsonl
  created atrain.sessions.jsonl
  created annotations.jsonl
  created media.index.jsonl
```

Open `atrain.toml` and fill in `[author]` (and `[project].repository` if you plan to
publish). The generated file is a working template; every section has a default.

> **Tip:** `atrain init --git-lfs` also runs `git lfs install` and tracks the shard
> and media pack patterns when `git-lfs` is available.

## 2. Stage some demo sessions

`stage-synthetics` writes deterministic synthetic sessions into local staging. It is a
development and demo aid, not the way real histories enter the archive.

```bash
atrain stage-synthetics --sessions 3
```

```text
staged 3 synthetic session(s)
  5671a392-1dd4-5fc2-b731-d9bb25c1e929
  814267d3-31d3-5e96-b9fd-14f4e193aa06
  ...
```

Staging lives in `.atrain/staging/` and is never committed.

## 3. Seal staging into shards

Sealing packs the staged sessions into immutable, zstd-compressed shards under
`shards/YYYY/MM/` and appends lines to the catalogs.

```bash
atrain seal
```

```text
3 sessions -> 2026-12-10T20-29-13Z-0a1614c9-0001 (1.4 KiB compressed)
sealed 3 session(s) into 1 shard(s), ...
```

Use `--dry-run` to see the plan without writing anything:

```bash
atrain seal --dry-run
```

## 4. Build the query database

The query database is a disposable SQLite projection of the shards. It is created
automatically the first time a browsing command needs it, but you can rebuild it
explicitly:

```bash
atrain query rebuild
```

```text
rebuilt query db: 1 shard(s), 3 sessions, 6 messages, 9 parts
```

`.atrain/query.db` is local and rebuildable. It is safe to delete.

## 5. Browse the archive

List sessions:

```bash
atrain ls
```

```text
SESSION                                STARTED              SOURCE     MODEL               MSGS TITLE
814267d3-31d3-5e96-b9fd-14f4e193aa06   2026-10-27T14:04:12.000Z synthetic  synthetic-model        2 Synthetic session 1
...
```

Show one session's timeline (full ID or any unique prefix):

```bash
atrain show 814267d3
```

```text
session 814267d3-31d3-5e96-b9fd-14f4e193aa06 | Synthetic session 1 | started ... | example / synthetic-model
  [0] user        2026-10-27T14:04:12.000Z
      text: Hello atrain! This is synthetic session 1 with unique marker SYNTH-UNIQUE-1.
  [1] assistant   2026-10-27T14:04:13.000Z
      thinking: Thinking about synthetic session 1...
      text: Synthetic response 1: all systems nominal.
```

Search it:

```bash
atrain search '"SYNTH-UNIQUE"'
```

> **FTS5 syntax:** bare hyphenated terms are parsed as expressions. Quote phrases that
> contain `-`, `:`, or other FTS operators: `atrain search '"parse error"'`.

Check archive health:

```bash
atrain status
atrain verify
```

## 6. Open the terminal UI

```bash
atrain tui
```

Use `?` for the in-app keymap, `d` for the dashboard, `s` for sessions, `f` for search,
and `q` to go back or quit. See [Terminal UI](../guide/tui.md) for the full tour.

## 7. Archive real sessions

Once the demo works, point atrain at your real source and run the single-writer save
loop. By default it scans the pi session root configured in `atrain.toml`:

```bash
atrain git save          # scan -> seal -> commit
atrain git sync          # push to the configured remote
```

No new sessions means no commit. See [Scanning real sessions](../guide/ingest.md) and
[Git automation](../guide/git-automation.md) for configuration and cron examples.

## Clean up

```bash
rm -rf /tmp/atrain-demo
```

Nothing outside that directory was touched.

Next: [Core concepts](concepts.md) explains what staging, shards, catalogs, and the
query database actually are.
