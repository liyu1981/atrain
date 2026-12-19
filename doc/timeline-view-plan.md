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

## 10. Implementation notes (as built)

- **Category mode needs an explicit `.mapping()`**: the lib's default mapping
  leaves `category`/`entries` undefined, which renders a flat timeline. The
  view passes an identity-shaped mapping onto the builder's field names.
- **Session = node**: `aggregateBy` buckets the bullets; default is `hour`
  (selector offers second…month) so each session usually gets its own bullet;
  same-bucket sessions stack as entries in one label. Timestamps are local
  `%Y-%m-%d %H:%M:%S` strings (`formatEventTimestamp`).
- **Zoom/pan/fit** mirror the Commits tab: +/− buttons scale the natural-size
  canvas (CSS `transform: scale`, clamped 0.15–4), drag-to-pan moves native
  scroll offsets past a 4px threshold, fit scales to the visible area. A
  sizer div reserves the scaled scroll extent.
- **Node labels**: source rendered as a colour-tinted pill (`harnessColor`,
  same recipe as the session viewer's tool pill) + truncated title
  (`truncateTitle`, 72 chars, builder-side; CSS ellipsis as backstop).
- **Axis direction**: newest at the left, oldest at the right — the view calls
  `.range([newest, oldest])` (formatted per aggregation via `formatAggBound`);
  the lib feeds range values into the d3 time-scale domain, and unsorted
  domains flip the axis. Computed over all sessions so toggling lanes doesn't
  move the axis.
- **First-mount blank bug (fixed)**: the ResizeObserver effect ran once on
  mount, but while the DB query is pending the view renders the loading panel
  (no scroll container), so the observer never attached and `natW` stayed 0 —
  the diagram only appeared after a tab switch remounted the view. The effect
  now re-runs when `sessionsQ.isPending` flips.
- **Commit refs**: one line per commit (hash chip + short subject snippet,
  20 chars + CSS ellipsis) below the session title, then a dashed `+N…`
  overflow chip opening a popup with the full mentioned-commit list (each row
  jumps to the Commits tab). Because the lib's optimizer/height pass runs
  *before* `renderCallback`, entries with commits reserve their final
  decorated height up front via `textStyle.min-height`
  (builder-side `labelMinHeight`: title line + one line per shown commit +
  overflow line) — otherwise the added lines would overflow the lane and
  collide with optimised neighbours.
- **Session titles** truncate at `TITLE_MAX = 32` chars (CSS ellipsis at
  13rem is the backstop).
- **Axis line colour**: bluish (`#60a5fa`) in light theme, white-ish
  (`#f8fafc`, a step brighter than the date text) in dark.
- **Optimizer OFF (the "super-deep node" bug)**: the lib's collision
  optimizer measures labels *before* `renderCallback` decorates them, shrinks
  them to ~100px, then stacks hundreds of px of padding trying to resolve
  phantom collisions — on real archive data that produced 900px+ labels and a
  ~940px lane (verified with a headless-Chromium repro against the real
  session/mention data). With `optimize(false)` the real data lays out
  compactly (lane ≈106px, labels 73–143px, natural alternating above/below
  placement). Overlaps in dense clusters are instead handled by:
- **Label cards**: opaque `--atrain-surface` background on the label text
  block (overlaps layer cleanly), the commit block stacked above the title
  block within a label (`z-index: 1`), and hover-to-front
  (`.milestones__group__label-horizontal:hover { z-index: 40 }`).
- **Inline-style overrides in `renderCallback`**: the lib writes an inline
  `width` on each label text box (gap to the next entry — 0px in dense
  clusters) and zeroes top/bottom padding inline; inline styles beat any
  CSS selector, so dense cards rendered as zero-width slivers ("some cards
  unformatted") and the card padding never applied. `decorate()` patches
  every `.milestones__group__label__text-horizontal` to
  `width: max-content` and removes the inline paddings; `labelMinHeight`
  reserves the +20px padding delta (10px top + 10px bottom) since the lib's
  height pass measures before the callback. Cards also carry a subtle
  `box-shadow`. In dark mode the card background deepens to `#0b1120` and
  the shadow gains a faint light rim (`0 0 0 1px rgba(148,163,184,0.14)`) —
  a pure black drop is invisible against the near-black page backdrop, so
  the rim is what makes the card edge and the layering read.
- **Bucket truncation (week/month views)**: a coarse bucket can hold dozens
  of sessions, so the builder (`agg` option, default `hour`) groups entries
  by the same partition the lib applies via `aggregateBy` (the lib groups on
  `aggregateFormat(parse(timestamp))` — the bound string `formatAggBound`
  produces) and keeps only the first `SESSION_ITEMS_MAX` (3) on the card.
  The lib positions bullets at the bucket *bound*, so dropping same-bucket
  entries moves nothing. Full per-bucket lists live in
  `result.sessionBuckets` (committer → bucket → sessions); the last shown
  item carries a `+N sessions…` chip (its extra line reserved via
  `labelMinHeight(commits, extraLines)`) opening a modal dialog (backdrop +
  ✕ + Escape to close) that lists every session in the period as card-style
  cells — source pill + title + commit chips, like the timeline nodes — in a
  responsive `auto-fill minmax(230px, 1fr)` grid; a cell opens the session,
  a commit chip jumps to the commit.
- **Committer selector**: a `MultiPicker` (custom glass multi-select — same
  tokens/pattern as `Picker`, custom check glyph, no native controls) sits
  before the aggregation control. Committers rank by contribution (session
  count, ties keep author order); the default selection is the top 5, and the
  user can change it (`selectedOverride`; `null` follows the default). The
  old lane-toggle legend row was replaced by this selector.
- **Recency stacking**: later (newer) sessions cover earlier ones. The lib
  gives no stacking order, so `decorate()` ranks labels by x position
  (axis is reversed → newest is leftmost) and writes the rank into a
  per-label `--tl-z` CSS variable — *not* an inline `z-index`, so the
  `:hover { z-index: 9999 }` rule can still raise a hovered card above
  everything.
  The popup is portaled to `<body>` — the glass Panel's `backdrop-filter`
  would otherwise become the containing block for a `fixed` popup and skew
  its viewport coordinates; outside-click close is by attribute, not
  `stopPropagation`.
- **Dark theme**: the lib hard-codes the date/time group title to `color:#000`
  (`.milestones__group__label__text__title`); overridden to a light colour in
  dark themes.
- **Commit markers**: `renderCallback` appends `⎇ sha7` chips after each
  via the render callback; delegated click → Commits tab `sel=` (the `+N…`
  chip → popup). Node hover shows a native tooltip (source · start time ·
  mention count). Git-committer colour matching was dropped:
  `linkCommitRows` doesn't expose `link_commits.committer` and chips stay
  neutral — a follow-up if wanted.
- **Lanes**: one per registered author (toml order), stable hash→hue lane
  colour via `committerColor`, bullets coloured by `harnessColor(source)`;
  legend chips toggle lanes; "show unregistered" adds one trailing lane
  (default off, per the registered-only policy).
- **Tab**: `timeline` is first in the strip and the default tab; the view is
  `React.lazy` so d3 stays out of the initial bundle. `rSearch` whitelist test
  updated (retired `search`/`dashboard` now fall back to `timeline`).
- **Files**: `src/app/timeline.ts` (pure builder), `getTimelineSessions` in
  `src/db/queries.ts`, `src/app/views/TimelineView.tsx`,
  `src/styles/timeline.css`, `src/types/d3-milestones.d.ts`,
  `tests/timeline.test.ts`.
