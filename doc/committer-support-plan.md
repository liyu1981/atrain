# Committer support plan (rev 3 — reviewed; plan only, no code yet)

Goal: make **committer** a first-class breakdown and search/filter segment in
both the TUI and the web viewer (review items 3 and 4 from the CLI/web parity
pass). This doc is the design; implementation waits for review.

## 0. Scope decision (rev 2)

**Committer = an author registered in `atrain/atrain.toml` (`[[authors]]`).**
Only registered identities form the committer dimension:

- the breakdown cards and the committer filters list exactly the manifest
  authors, displayed as **git name + email + `hash7`** (e.g.
  `Ada Lovelace <ada@example.com> (8c74fff3)`; the long form in cards and
  pickers, the name with `hash7` in tight spots);
- sessions whose shard-path author hash is **not** registered are excluded
  from committer breakdowns and never match a committer filter (they remain
  fully visible everywhere else; totals in committer cards are therefore
  "of registered authors", not of the whole archive);
- no git-author field is added to `commits.jsonl`: a commit's committer
  segment is derived from the sessions whose messages mention it (see §4).

This keeps the dimension stable (manifest hashes are the stable key), needs
**no data-format migration**, and avoids inventing identities for people who
never registered a source.

## 1. Attribution

- Sessions are structurally per-author: shard paths are
  `atrain/shards/<author_hash>/…`, so
  `sessions.shard_id → shards.path` carries the author hash; take the path
  prefix before the first `/`.
- Display names come from the manifest: `[[authors]] { name, email, hash }`.
- Two helpers in core (`query.rs` or `listing.rs`):
  - `author_of_session(conn, session_id) -> Option<String>` (hash),
  - `registered_authors(conn, manifest) -> Vec<(hash, name)>` for cards and
    picker rows (manifest order, or sorted by name).

## 2. Data changes

None to committed artifacts:

- `commits.jsonl` / `messages.jsonl` schemas stay as they are.
- Query-DB mirror tables stay as they are; the Commits-tab committer filter
  joins them: `link_mentions.commit_sha → link_messages.session → session
  author` (the viewer's and the CLI's DB both carry these tables).
- The only new core surface is the §1 helpers plus a
  `SearchRequest.author: Option<String>` (hash) filter applied as
  `AND s.id IN (SELECT id FROM sessions s JOIN shards … WHERE prefix = ?)`.

## 3. TUI (review item 3)

- **Stats view**: new card *by committer*: one row per registered author —
  `name (hash7) · N sessions · M messages`; authors with zero sessions still
  listed (they may have registered a source but not staged yet).
- **Search view**: seventh filter field `committer` (cycle over registered
  authors); `FILTER_FIELDS` grows to 7 and the filter-cycle snapshot test
  updates.
- Sessions list gains a committer filter in the filters toolbar (cycle over
  registered authors, same pattern as the source cycle): a `SessionFilter`
  field plus the listing SQL join.

## 4. Web viewer (review item 4)

- **Stats**: by-committer card (bar chart via the existing `barY` helpers)
  next to the per-source breakdown; counts from the §1 helpers.
- **Sessions tab**: committer `<Select>` in the filter row
  (URL param `committer=<hash>`, synced like `source`/`session`), fed by the
  registered authors.
- **Search tab**: committer select alongside source/project/agent/provider;
  part of the query cache key and `rSearch` params.
- **Commits tab**: committer filter over commit rows via the join in §2 —
  a commit matches the selected author when any of its mentioning messages
  belongs to one of that author's sessions (a commit mentioned by two
  authors' sessions matches both).

## 5. Compatibility

- No migrations: attribution is derived at query time from shard paths and
  the manifest; old query DBs keep working (helpers run against whatever
  tables exist).
- Unregistered sessions simply never match a committer filter and stay out
  of committer cards (see §0) — but `atrain doctor` grows a check that warns
  when shard author hashes have no `[[authors]]` entry ("unregistered
  committer <hash7> found in shards; run `atrain setup register`"). It should
  never fire on a healthy repo; it is the safety net for §0.

## 6. Tests

- Core: author-of-session helper (fixture shards under two author hashes);
  `search` author filter; by-committer rollup; doctor unregistered-committer
  warning.
- Viewer: `rSearch` committer param round-trip; commits-filter join logic.
- TUI: filter-field count/cycle test; stats snapshot with two registered
  authors plus one unregistered shard.

## 7. Rollout order

1. Core helpers + search author filter + rollup + doctor warning.
2. TUI stats card + search field + sessions-list committer filter.
3. Viewer stats card + sessions/search/commits filters.
4. Docs (`website/docs/*`, skill sync) + search index.

## 8. Decisions (reviewed)

1. Display: git **name + email + `hash7`** everywhere the committer is shown.
2. Strictly registered-only cards/filters; the doctor warns about unregistered
   committer hashes found in shards as the safety net.
3. TUI sessions-list committer filter ships in rollout step 2, not a
   follow-up.

No open questions remain; implementation may start.