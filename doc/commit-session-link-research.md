# Conversation ↔ commit link research (rev 2)

Status: approach M **implemented** (`atrain links`, `crates/atrain-core/src/links.rs`);
maker model still research-only. Rev 1 proposed a shard-structural anchor;
the owner rejected it and restated the goal. Rev 2.1 clarifies scope: **normal
git commits are the first-class citizens**; atrain seal commits are ordinary
commits in this model, not a special case. Rev 3 adds the owner's alternative:
a **message-level mention map** (approach M) as the evidence layer.

## Scope

- **Normal commits** (features, fixes, docs, CI) are what the link file is
  *for*. A seal commit is just another commit and gets the same maker
  treatment — no anchor, no preferred tier, no special handling anywhere.
- Sessions are read from the atrain archive (that is where conversations
  live); the commits being linked are the repo's own git history.

## Revised goal

- **Primary**: for each git commit, know the session that *did* the commit —
  "the last session that worked on it".
- **Conversation view**: each conversation maps to one commit of record.
  Open semantic (flagged, not resolved): "one commit" = the conversation's
  **last commit (tip)**, or a **workflow convention** of one commit per
  conversation. Recommended: record the full ordered list of commits a session
  made and mark the last one `primary`, which satisfies both readings and
  never loses information.
- A session can make many commits (this repo's history proves it: single
  sessions span 5–15 commits), so "one commit per conversation" cannot be a
  hard constraint on history — only on future workflow (see D4).

## What rev 1 got wrong (and what the probes still teach)

- **Structural shard-join removed entirely**: `git log --diff-filter=A` on
  shards + the session catalog gives exact session→shard-commit pairs, but the
  *timing* of archive flushes is a user choice (flush at a feature commit, or
  batched after many commits). The shard-add commit is where records landed,
  not where work happened. Not used by the maker model at all.
- **SHA mentions** (probe: 16 unique 40-hex strings in one shard, 3 matching
  this repo's 208 commits): still useful, but reinterpreted as *maker
  evidence*, not attribution. The maker session sees the new SHA in its own
  command output shortly after committing; later sessions see it when they
  read `git log`. First-mention time relative to commit time separates them.
- **Time windows + cwd**: still the recall/ambiguity backbone; concurrent
  sessions make a plain window join ambiguous, which the maker model resolves.

## Maker model (primary direction: commit → session)

For each commit C (hash H, committer time T, repo R):

1. **Candidates**: sessions whose cwd maps to R and whose activity window
   covers T (grace window for clock skew), plus sessions whose records mention
   H.
2. **Maker evidence tiers**:
   - `tool-output`: H appears in the session's tool-result text at time ≥ T,
     with the smallest positive delta (commit-command output). Strongest.
   - `window`: C falls in exactly one candidate session's window. Strong.
   - `window-ambiguous`: several sessions overlap → mark `ambiguous`, list
     candidates ordered by proximity to T; never silent single attribution.
   - `mention-later`: H only quoted by sessions whose first mention is far
     after T (they read git log later) → not makers; ignored.
3. **Last-session rule**: when candidates remain after tiering, the maker is
   the *last* session active before T (matches "the last session works on it").
4. **No session**: commits made outside any archived conversation (pure human
   commits, or unarchived machines) get `session: null` — an honest gap, not
   an error.

## Conversation view (session → commit)

- Ordered list of commits attributed to the session (maker assignments above),
  with `primary` = the last one made, if a single-commit-per-conversation view
  is wanted.
- Sessions with no commits (research/planning-only conversations) appear with
  an empty list — again honest gaps.

## Future-workflow direction (D4, prospective)

Any commit tooling — `atrain commit`, a git hook, or a wrapper the agent uses —
could record a `Sessions: <uuid>` trailer (env var or flag) so future commits
carry an exact link from day one. This is commit-tooling-generic; `atrain
commit` is just one caller. Retro-fitting is impossible; opt-in complement,
not part of the generated file.

## Approach M — message-level mention map (rev 3)

Idea: for every conversation **message id**, record whether it mentions any
commit hash, in both directions:

- forward: `message_id → [{token, form, resolved, sha?, kind}]`
- reverse: `commit sha → [message_id, …]`

This is the evidence layer the maker model consumes, and the reverse map is
also viewer fuel ("which messages talked about this commit").

### Problem 1 — any human language, short and long hash forms

- **Language-agnostic matching**: match hex runs with ASCII lookaround
  boundaries, never `\b` (word boundaries misbehave next to CJK/emoji):
  long form `(?<![0-9a-fA-F])[0-9a-fA-F]{40}(?![0-9a-fA-F])`; short form
  `{7,12}` with the same boundaries. A hash glued to Chinese text still
  matches; the lookarounds only exclude *more hex digits*.
- **Form split by length**: exactly-40 runs are long form; 7–12 runs are short
  candidates; 64-digit runs are sha256 (shard hashes, record hashes) and are
  excluded by the boundary rule; other lengths dropped.
- **Short-form validation**: 7–12 hex runs are flooded by lookalikes — dates
  (`20261216` is 8 hex digits), issue numbers, phone fragments. A short token
  counts as a commit mention only if its prefix resolves to **exactly one**
  commit in the target repo (git's own uniqueness rule for abbreviations).
  Unresolvable tokens are dropped from the reverse map; optionally kept in the
  forward map as `resolved: false` for auditing.
- **Case**: accept `A-F` as well as `a-f`, normalize to lowercase before
  resolution (git shas are lowercase).
- **URL form**: `…/commit/<sha>` occurrences count too (the sha sits between
  `/` and a boundary), tagged `kind: url`.
- **Validation source**: the target repo's `git rev-list --all` (full shas)
  plus a prefix index `prefix(7..12) → {sha | ambiguous}` built once per run.

### Problem 2 — efficient scanning

- **One streaming pass per shard**: zstd-decompress → line-parse → scan only
  the string fields of message/part records; never materialize the tree.
- **The regex is the candidate filter** (linear in text bytes); validation is
  O(1) hash lookups per candidate against the prefix index.
- **Parallelism**: shards are independent → one task per shard (threads or
  rayon), merged in deterministic order so generated files diff cleanly.
- **Incremental**: cache the map per session keyed by the session's record
  hash (the staging cursor already knows which records changed); rescan only
  changed sessions. The reverse map is rebuilt from the forward map — cheap.
- **Scale sanity**: today's archive is tens of MB uncompressed; a single pass
  is sub-second and JSON parsing dominates, not the regex. At GB scale,
  parallel + incremental keeps it bounded.
- **Flood control**: short-form candidates are validated before storage;
  long-form runs are inherently rare; summaries quoting many shas land in the
  forward map but never dominate maker attribution (first-mention timing and
  part-kind weighting still apply).

### Matching algorithm (steps 1–2 in detail)

**Step 1 — commit vocabulary.** `git log --format=%H,%ct` on the default
branch (refs behind a flag) yields the commit set the map can resolve against:

- exact set `S` of 40-char shas → O(1) long-form membership;
- the same shas sorted lexicographically → short forms resolve by *range
  query*: bisect for the interval of shas starting with the token. Interval 1
  → resolved; >1 → ambiguous (dropped); 0 → unresolved (dropped from reverse,
  optionally kept forward as `resolved: false`). This is git's own
  abbreviation rule ("unique prefix wins") with no trie or prefix-dict to
  maintain.

**Step 2 — streaming pass + message→commit matching.** Per shard, one stream
(zstd → JSONL lines), no tree materialization:

1. Parse the line; keep only message/part records' human-visible text
   (`PartRecord.text`, optionally later string leaves of `arguments`).
   Mentions attribute to the **parent message id** (`part.message_id`), with
   `session_id` carried for the maker join. Metadata fields (ids, paths,
   sha256s) are never scanned — hex-lookalikes live there, and a mention is
   by definition in text a human or tool wrote.
2. Candidate extraction: the two boundary-aware case-insensitive hex regexes
   above. The lookarounds do form splitting for free (40-runs can't match the
   short pattern, 64-runs match neither, CJK-adjacent runs still match).
3. Resolution per candidate: lowercase; len 40 → membership in `S`; len 7–12
   → range query; resolved → forward mention
   `{message_id, session_id, ts, mentions: [{token, form, sha, kind}]}`
   (`kind`: bare vs `/commit/<sha>` url); unresolved/ambiguous dropped from
   the reverse map.
4. Aggregate: messages with ≥1 resolved mention emit one
   `links/messages.jsonl` line; `links/commits.jsonl` is the forward map
   inverted (sha → sorted message ids), merged across shards deterministically.
5. Incremental: per-session cache keyed by the session's record hash (the
   staging cursor knows what changed); unchanged sessions reuse cached
   entries; the reverse map is always a cheap inversion of the forward map.

**Worked examples.**

- `…sealed as ff107c069e2626625678428533acaa43b0783a31` → 40-run → in `S` →
  mention attributed to that message id.
- `moved badge (20b8077)` → 7-char run → unique range → resolved short form.
- `on 20261216 we fixed it` → 8-digit run is a valid hex candidate but no sha
  starts with it → dropped. Validation, not the regex, carries the precision.
- `提交abc1234def完成` → CJK-adjacent 9-hex run matches (lookarounds only
  exclude hex digits), resolves or drops by the same rules.

**Complexity.** O(bytes of part text) for the scan (regex is linear),
O(m·log n) for m candidates against n commits, one pass per shard, shards
parallelizable; JSON parsing dominates, not matching. Nothing fuzzy: a mention
is lexical + vocabulary-validated; semantic "which session made this commit"
stays in the maker-model layer on top.

### Storage

- `links/messages.jsonl`: one line per mentioning message:
  `{message_id, session_id, ts, mentions: [{token, form, resolved, sha?, kind}]}`
- `links/commits.jsonl`: reverse: `{sha, subject, messages: [message_id, …]}`.
  The commit subject rides along so a viewer (web graph included) gets a
  glanceable title from one file download, with no git round-trip.
- Both generated and committed; regenerated incrementally.
- Alternative placement: flat root files (`mention-messages.jsonl`,
  `mention-commits.jsonl`). A `links/` directory keeps the root clean and has
  room for future link kinds. Recommended: `links/` (rev 3.1 places it under
  the repo's atrain folder: `atrain/links/`).

### Implementation status (rev 3.1)

- `crates/atrain-core/src/links.rs`: `CommitVocab` (git rev-list + range
  queries), `extract_tokens` (maximal hex runs), `scan_shards`, `run`; CLI
  `atrain links [--json] [--out <dir>]` writes `links/messages.jsonl` +
  `links/commits.jsonl`. Unit tests cover form splitting, sha256 exclusion,
  CJK-adjacent matches, unique/ambiguous prefix resolution, shard scan, and
  the writer.
- **Deviation from the regexes above**: the Rust `regex` crate has no
  look-around, so extraction matches maximal hex runs (`[0-9a-fA-F]{7,}`) and
  classifies by run length (40 = long, 7–12 = short, else dropped). The run
  *is* the boundary, so CJK-adjacency and sha256 exclusion behave exactly as
  specified.
- **v1 rescans every shard per run**; the per-session incremental cache stays
  a follow-up (archive is small enough today).
- Measured on this repo: 496 mentioning messages, 197 commits, 1597 validated
  mentions; duplicate tokens within one message are kept per occurrence.
- **Rev 3.2 automation**: `atrain seal` regenerates the map after sealing
  (skippable with `--no-links`; the TUI seal action does the same, best
  effort with a "links skipped" note), and `atrain commit` stages
  `atrain/links/` alongside shards/catalogs when present.

## Output form and placement

- Committed generated file at a **repo-root path outside the archive spec**
  (e.g. `commit-links.jsonl`): the `atrain/` directory owns the shard/catalog
  pipeline and should not gain derived artifacts. One line per commit
  `{commit, session, confidence, evidence[], ts}`, plus a reverse index
  mapping session → ordered commits (second file or `sessions` array).
- On-demand CLI (`atrain links --json`) generating/validating the same data.
- Viewer/docs surface later, rendering whichever artifact exists.
- Git notes (`refs/notes/atrain`) remain a complement, never the file.

## Pitfalls (rev 2)

- Cross-repo and quoted SHAs (compaction summaries quote many at once):
  rev-list validation + first-mention-time weighting; summaries discounted.
- Force-push/rebase invalidates SHAs: regenerate against the live rev-list;
  drop mentions of nonexistent objects.
- Concurrent sessions: `window-ambiguous` tier; proximity ordering only.
- Clock skew: session ms vs committer seconds; grace window on the window tier.
- Batched archiving (owner's point): shard timing must never feed attribution.
- Human commits with no conversation: explicit `null`, not dropped silently.

## Implementation sketch (when approved)

1. Enumerate commits on the default branch (`git log --format=%H,%ct`).
2. Build the message-level mention map (approach M) per the matching
   algorithm above: commit vocabulary + range queries, streaming per-shard
   pass, boundary-aware hex regexes; emit `links/` files.
3. Build per-session activity spans from the archive (cwd-mapped sessions).
4. Maker model tiers above, reading validated mentions from the mention map.
5. Emit commit-keyed JSONL + reverse session→commits index; unit-test the
   tiering and the mention scan against fixtures (maker-with-mention,
   ambiguous overlap, null human commit, summary-quote noise, CJK-adjacent
   hash, short-form date false positive, sha256 exclusion).