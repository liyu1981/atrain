# Tags, notes, and diffs

Shards are immutable, so atrain keeps human metadata in a separate append-only file.
Tags and notes live in `annotations.jsonl` (plain Git, never LFS) and are materialized
into the query database. No shard is ever rewritten to add a note.

## Add a tag

```bash
atrain annotate <session> --tag interesting
atrain annotate <session> --tag review-later
```

## Add a note

```bash
atrain annotate <session> --note "reviewed 2026-11-01; retry fixed the timeout"
```

`--tag` and `--note` are mutually exclusive in a single invocation; run the command
twice to add both. The session argument accepts a full ID or a unique prefix.

## List annotations

```bash
atrain annotations
atrain annotations --session 814267d3
atrain annotations --kind tag
atrain annotations --kind note
atrain annotations --value interesting
```

Filters compose: for example, `atrain annotations --kind tag --value review-later`
shows every session tagged for review.

## Why a separate file?

- **Append-only** — adding a tag cannot corrupt or invalidate a shard hash.
- **Mergeable** — plain JSONL lines merge far more cleanly than rewritten binary
  shards.
- **Rebuild-safe** — annotations survive `atrain query rebuild` because they are
  replayed into the new database from `annotations.jsonl`.
- **Cheap** — no decompression, recompression, or LFS upload for a one-word note.

## Compare sessions

```bash
atrain diff <session-a> <session-b>
```

The output aligns turns and tool sequences:

- `same` — aligned turn with identical content;
- `changed` — aligned turn with a text-similarity score;
- `only-A` / `only-B` — turns that exist in one session but not the other.

This is a structural comparison, not a line diff. It is designed for questions such as
"did the retry change the tool calls?" or "where did these two runs diverge?".

## Export annotations

Annotations are part of the query database and are included where relevant in
`--json` output. For a durable copy, `annotations.jsonl` is already a plain-text file
in the archive repository; back it up with the rest of the repository.

Next: [Exporting](export.md).
