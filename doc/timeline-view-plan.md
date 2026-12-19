# Plan — Timeline view (d3-milestones)

Status: proposed (no code yet). Target: `web_viewer`, new `timeline` tab.

## 1. Goal

A timeline view of the archive where:

- **each registered committer gets one timeline lane** (one `d3-milestones`
  category), coloured distinctly;
- **each session is a node** on its committer's lane, carrying its
  **source** (harness), **timestamp** (`started_at`) and **title**;
- **git commits mentioned inside the session** are marked on/next to the node
  (from the existing links projection).

Reference visual: `d3-milestones` story
`example-13-issue-80` (categories + entries + per-item styling) —
<https://walterra.github.io/d3-milestones>, lib:
<https://github.com/walterra/d3-milestones>.

Non-goals (v1): commit-graph edges on the timeline (that stays in Commits
tab), editing/annotation, server-side anything.

## 2. Data sources (all already in the viewer)

| What | Where | Notes |
|---|---|---|
| Sessions + time + title + source | `sessions` table (`id, title, source_kind, started_at, ended_at, model_provider, model_id`) | query DB |
| Session → committer | `sessions.shard_id → shards.path` → committer dir (`atrain/shards/<hash>/…`) | same derivation as `getCommitStats` in `db/queries.ts` |
| Committer identity/labels | `[[authors]]` in `atrain.toml` via `app/authors.ts` (`parseAuthors`, `authorLabel`) | **strictly registered-only** policy: unregistered shard hashes are excluded everywhere else; see §7 decision point |
| Session → mentioned commits | `link_mentions (session, message_id, commit_sha)` | links projection, localised by `useLinksGraph` |
| Commit meta (subject/date/git-author) | `link_commits (sha, subject, date, parents, committer)` | same |

New query (pure SQL, one place): `getTimelineData(db)` in `db/queries.ts`
returning `{ session_id, title, source_kind, started_at, committer }[]` plus
`{ session_id, commit_sha }[]` (distinct mentions). No new sync work, no new
JSONL — the links tables are already fetched and ingested.

## 3. Library integration

- Add `d3-milestones` (+ its CSS) as a dependency. It pulls a slice of d3;
  keep it out of the main bundle with `React.lazy` on the view component.
- Render into a `div` via `useEffect` + ref; rebuild on filter/data change:
  `milestones(sel).mapping(…).parseTime(…).aggregateBy(…).optimize(true)
  .onEventClick(…).renderCallback(…).render(events)`.
- Timestamps: `started_at` is epoch ms; `parseTime` expects a d3-time-format
  specifier, so pre-format event timestamps to local `'%Y-%m-%d %H:%M'`
  strings in the builder (pure function, unit-testable).
- `aggregateBy('day')` default (user-selectable: hour/day/week/month):
  sessions in one bucket render as stacked entries via the `entries`
  mapping, exactly like example-13's `versions` list. `optimize(true)` for
  label overlap.
- Theming: dark mode via CSS overrides on the rendered SVG/classes +
  `categoryStyle`/`bulletStyle` per-event style objects.

### Spike needed before building (half a day)

1. **Category lanes**: confirm `mapping({ category: 'committer' })` renders
   one horizontal timeline *per category* (the Windows/Mac example suggests
   yes, with individual category styling). Fallback if not: render one
   `d3-milestones` instance per committer, stacked vertically with a shared
   header — slightly more DOM, identical UX.
2. **Commit markers**: the lib has no secondary-marker concept. Chosen
   approach: `renderCallback` overlay — after render, append small commit
   chips/badges under each session bullet from a `data-session-id` join.
   Fallback: append sha7s to the event text (`title · ⎇ abc1234`).
3. Epoch-ms → parseTime formatting round-trip (should be trivial).

## 4. Colours

- **Lane (committer) colour**: stable hash→hue palette derived from the
  committer hash (same idea as `modelRanks`/`modelColor` in `linksGraph.ts`:
  deterministic, distinct for the handful of registered authors). Applied via
  `categoryStyle` on the category label + lane accent.
- **Session bullet**: coloured by **source/harness** reusing
  `harnessColor()` — so within a committer's lane you read the source at a
  glance; the lane colour reads the committer.
- **Commit markers**: neutral by default; outlined in the *git* committer's
  lane colour when `link_commits.committer` equals the session's committer
  (self-mention), muted otherwise.
- Legend: committer→colour chips (from `parseAuthors` labels) + source→colour
  chips.

## 5. Interactions / cross-links

- **Click session node** → navigate `/r?repo=…&tab=sessions&session=<id>`
  (existing param).
- **Click commit marker** → `/r?repo=…&tab=commits&sel=<sha>` — the Commits
  tab already adopts `sel=` as preselection (used by search cross-links).
- **Hover** → `onEventMouseOver` tooltip: title, source, started/ended,
  mention count; native `title` on commit chips (subject + date).
- Header filters (URL-param backed where cheap): committer chips (multi),
  source chips, aggregation selector. Reuse the `committer` filter concept
  from CommitsView.

## 6. UI placement

- Extend `ArchiveTab` in `app/rSearch.ts` with `'timeline'`; render
  `<TimelineView />` in `routes/r.tsx`. **Timeline is the first tab** —
  reorder the tab strip to `timeline | sessions | commits | stats` and make
  `timeline` the default tab when no `tab=` param is present (the current
  default falls through to StatsView). (Note: the pre-existing
  `tests/rSearch.test.ts` failure is about the stale `search` tab
  expectation — update that whitelist in the same commit that adds
  `timeline`.)
- View shell: `Glass` panel, sticky header (filters + legend), scrollable
  timeline canvas, empty states for "no registered committers" / "no
  sessions".

## 7. Decision points (flagged, defaults chosen)

1. **Unregistered committers**: policy is registered-only everywhere, so
   default = registered lanes only. Option: an "other" lane toggle for
   sessions whose shard hash has no `[[authors]]` entry (off by default).
2. **Sessions with no commits mentioned**: shown as plain nodes (no
   markers). Not filtered out — they are the timeline's context.
3. **Multiple mentions of the same commit within a session**: dedupe to one
   marker per (session, sha).
4. **Very dense archives**: aggregation + filters handle it; if a committer
   lane still overflows, `optimize` + collapsed entries per bucket.

## 8. Testing

- `getTimelineData` + the pure event builder (timestamps, category assignment,
  marker assembly, dedupe) — vitest against the real archive fixture, like
  `tests/media.test.ts`.
- d3 rendering itself is not jsdom-testable; verify manually in dev server
  (existing `pnpm dev` flow) and via the spike stories.
- Update `rSearch.test.ts` whitelist for the new tab.

## 9. Implementation steps

1. Spike: d3-milestones category lanes + renderCallback overlay in a scratch
   page (decides §3 fallbacks).
2. `getTimelineData` query + event builder + tests.
3. `TimelineView` shell: lazy component, tab wiring (timeline first, default
   tab), filters, legend.
4. d3 integration: mapping/aggregate/colors/theme, session click.
5. Commit markers + `sel=` cross-link, hover tooltips.
6. Polish: dark theme pass, empty states, perf check on the real archive.
