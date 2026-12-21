// Pure data shaping for the Timeline view: sessions grouped into one
// d3-milestones lane per (registered) committer, one node per session, with
// the git commits each session mentioned attached to the node.
//
// Everything here is deterministic and DOM-free so it is unit-testable; the
// view only handles rendering and interaction.
import type { AuthorEntry } from './authors';
import { authorLabel } from './authors';
import { harnessColor } from './linksGraph';
import type { TimelineSessionRow } from '~/db/queries';

export type { TimelineSessionRow };

/** A git commit referenced by a session (from the links projection). */
export interface TimelineCommitRef {
  sha: string;
  subject: string;
  date?: string | null;
}

/** One d3-milestones entry (a session node). Field names match the lib's
 *  default mapping: `timestamp`, `text`, `id`, `bulletStyle`. */
export interface TimelineSessionEvent {
  /** Session id; also the rendered label's DOM id. */
  id: string;
  /** Local `%Y-%m-%d %H:%M:%S`, parsed by the lib's parseTime. */
  timestamp: string;
  /** `<source> · <title>` fallback text (the view rebuilds the label with a
   *  source pill + truncated title in its render callback). */
  text: string;
  /** Display title, truncated to `TITLE_MAX` with an ellipsis. */
  title: string;
  sourceKind: string;
  startedAt: number;
  endedAt: number | null;
  /** Commits this session mentioned (deduped per sha). */
  commits: TimelineCommitRef[];
  /** Item style applied by the lib at render time. Entries with commits get
   *  a block display + reserved two-line height so the lib's optimizer
   *  measures the final label box before the render callback decorates it. */
  textStyle?: Record<string, string>;
  bulletStyle: Record<string, string>;
  /** Aggregation bucket this session falls in (the lib-parseable bound
   *  string `formatAggBound` produces — same partition the lib applies via
   *  `aggregateBy`). */
  bucketKey: string;
  /** 0-based position within the bucket, time-ordered. */
  posInBucket: number;
  /** Total sessions in the bucket (may exceed what the card renders). */
  bucketSize: number;
}

/** One d3-milestones timeline object: a category lane plus its entries. */
export interface TimelineLane {
  /** Registered committer hash, or the literal `unregistered` sentinel. */
  committer: string;
  /** Lane label (authorLabel, or `unregistered (hash7)`). */
  category: string;
  categoryStyle: Record<string, string>;
  entries: TimelineSessionEvent[];
}

export interface BuildTimelineOptions {
  sessions: TimelineSessionRow[];
  /** (session, sha) mention pairs; duplicates are collapsed here. */
  mentions: Array<{ session: string; sha: string }>;
  /** Commit sha -> subject/date for marker labels. */
  commitMeta?: Map<string, { subject: string; date?: string | null }>;
  /** Registered committers (`[[authors]]`); defines lane order. */
  authors: AuthorEntry[];
  /** Render a trailing lane for unregistered shard hashes (default false). */
  includeUnregistered?: boolean;
  /** Aggregation the view renders under (default `hour`). Dense buckets
   *  (week/month) are truncated to `SESSION_ITEMS_MAX` sessions on the card;
   *  the full lists land in `sessionBuckets` behind a `+N…` chip. */
  agg?: string;
}

export interface TimelineBuildResult {
  lanes: TimelineLane[];
  /** Sessions rendered inside lanes. */
  sessionCount: number;
  /** Sessions dropped because their committer is not registered. */
  skippedUnregistered: number;
  /** Full per-bucket session lists (committer -> bucket key -> sessions in
   *  time order), including the ones truncated off the cards. */
  sessionBuckets: Map<string, Map<string, TimelineSessionEvent[]>>;
}

export const UNREGISTERED = 'unregistered';

/** Commit chips shown inline before the `+N…` overflow chip. */
export const COMMIT_CHIPS_MAX = 3;

/** Sessions shown inline on a bucket card before the `+N…` overflow chip
 *  opens the full list (week/month buckets can hold dozens). */
export const SESSION_ITEMS_MAX = 3;

/** Node-label line box, px. Must stay in sync with the line-heights in
 *  timeline.css (.tl-node-title / .tl-commit-item / .tl-commit-row). */
const TITLE_LINE_PX = 16;
const COMMIT_LINE_PX = 16;
/** Gap between the title line and the commit block, px (.tl-commit-row). */
const COMMIT_ROW_GAP_PX = 1;
/** Extra vertical px the label card adds once decorate() runs: 10px top +
 *  10px bottom padding from timeline.css. The lib zeroes both inline and
 *  decorate() restores them, but the lib's lane-height pass measures
 *  before that — reserve the delta so lanes fit the final cards. */
const CARD_PADDING_PX = 20;

/** Reserved `min-height` for an entry's label, or undefined for single-line
 *  (commit-less) labels. The lib's optimizer/height pass runs *before* the
 *  render callback decorates labels, so entries with commits reserve their
 *  final decorated height up front: one title line, then one line per shown
 *  commit chip, plus one for the `+N…` overflow chip when present.
 *  `extraLines` reserves additional block lines the render callback appends
 *  (the `+N…` sessions chip on a truncated bucket's last shown item).
 *  `display: block` goes alongside (min-height is ignored on inline boxes). */
export function labelMinHeight(
  commitCount: number,
  extraLines = 0,
): string | undefined {
  const commitRows =
    commitCount <= 0
      ? 0
      : Math.min(commitCount, COMMIT_CHIPS_MAX) +
        (commitCount > COMMIT_CHIPS_MAX ? 1 : 0);
  const rows = commitRows + extraLines;
  if (rows <= 0) return undefined;
  return `${
    TITLE_LINE_PX +
    COMMIT_ROW_GAP_PX +
    COMMIT_LINE_PX * rows +
    CARD_PADDING_PX
  }px`;
}

/** Long session titles are truncated on node labels (CSS ellipsis is the
 *  second line of defence). */
export const TITLE_MAX = 32;

export function truncateTitle(title: string, max = TITLE_MAX): string {
  const t = title.replace(/\s+/g, ' ').trim();
  return t.length > max ? `${t.slice(0, max - 1).trimEnd()}…` : t;
}

/** Stable colour per committer hash (same hash -> same colour, everywhere). */
export function committerColor(hash: string): string {
  let h = 0;
  for (let i = 0; i < hash.length; i++) {
    h = (h * 31 + hash.charCodeAt(i)) >>> 0;
  }
  return `hsl(${h % 360} 62% 52%)`;
}

/** Duration of one aggregation bucket in ms, for computing the "last N
 *  <units>" cutoff. Months use the average month length (30.44d). */
export function aggUnitMs(agg: string): number {
  switch (agg) {
    case 'second':
      return 1_000;
    case 'minute':
      return 60_000;
    case 'hour':
      return 3_600_000;
    case 'day':
      return 86_400_000;
    case 'week':
      return 604_800_000;
    case 'month':
      return 2_629_800_000;
    default:
      return 3_600_000;
  }
}

const pad2 = (n: number): string => String(n).padStart(2, '0');

/** Local-time `%Y-%m-%d %H:%M:%S` for an epoch-ms timestamp. */
export function formatEventTimestamp(epochMs: number): string {
  const d = new Date(epochMs);
  return (
    `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ` +
    `${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`
  );
}

/** Monday-first week number (00 before the year's first Monday), matching
 *  d3-time-format's `%W` closely enough for axis bounds. */
function weekOfYear(d: Date): number {
  const dayIndex = Math.floor(
    (new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() -
      new Date(d.getFullYear(), 0, 1).getTime()) /
      86_400_000,
  );
  const jan1Dow = new Date(d.getFullYear(), 0, 1).getDay();
  const daysToFirstMonday = (8 - jan1Dow) % 7;
  if (dayIndex < daysToFirstMonday) return 0;
  return Math.floor((dayIndex - daysToFirstMonday) / 7) + 1;
}

/** Format an epoch-ms as a boundary string the lib can re-parse for
 *  `.range()` under the given aggregation: same specifier the lib uses for
 *  `aggregateFormatParse` (see d3-milestones `_aggregate_formats`). Used to
 *  feed a reversed domain ([newest, oldest]) so the axis runs latest→oldest
 *  left to right. */
export function formatAggBound(epochMs: number, agg: string): string {
  const d = new Date(epochMs);
  const ymd = `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
  const hm = `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  switch (agg) {
    case 'second':
      return `${ymd} ${hm}:${pad2(d.getSeconds())}`;
    case 'minute':
      return `${ymd} ${hm}`;
    case 'hour':
      return `${ymd} ${pad2(d.getHours())}:00`;
    case 'day':
      return ymd;
    case 'week':
      return `${d.getFullYear()} week ${pad2(weekOfYear(d))}`;
    case 'month':
      return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}`;
    default:
      return formatEventTimestamp(epochMs);
  }
}

/**
 * Build the lane list. Lane order follows the registered authors; sessions
 * whose committer hash is not registered are skipped (policy: the committer
 * dimension is strictly registered-only) unless `includeUnregistered`.
 */
export function buildTimelineData(opts: BuildTimelineOptions): TimelineBuildResult {
  const {
    sessions,
    mentions,
    commitMeta,
    authors,
    includeUnregistered = false,
    agg = 'hour',
  } = opts;

  const registered = new Set(authors.map((a) => a.hash));
  const byCommitter = new Map<string, TimelineSessionRow[]>();
  let skippedUnregistered = 0;
  for (const s of sessions) {
    const hash = s.committer;
    let key: string;
    if (hash && registered.has(hash)) {
      key = hash;
    } else if (includeUnregistered) {
      // One trailing lane for every session without a registered committer.
      key = UNREGISTERED;
    } else {
      skippedUnregistered += 1;
      continue;
    }
    const list = byCommitter.get(key);
    if (list) list.push(s);
    else byCommitter.set(key, [s]);
  }

  // (session, sha) dedupe across all mentions.
  const seen = new Set<string>();
  const commitsBySession = new Map<string, TimelineCommitRef[]>();
  for (const m of mentions) {
    const key = `${m.session}\u0000${m.sha}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const meta = commitMeta?.get(m.sha);
    const list = commitsBySession.get(m.session);
    const ref: TimelineCommitRef = {
      sha: m.sha,
      subject: meta?.subject ?? m.sha.slice(0, 7),
      date: meta?.date ?? null,
    };
    if (list) list.push(ref);
    else commitsBySession.set(m.session, [ref]);
  }

  const toEvent = (s: TimelineSessionRow): TimelineSessionEvent => {
    const color = harnessColor(s.source_kind);
    const title = truncateTitle(s.title ?? '(untitled)');
    const commits = commitsBySession.get(s.id) ?? [];
    return {
      id: s.id,
      timestamp: formatEventTimestamp(s.started_at),
      text: `${s.source_kind} · ${title}`,
      title,
      sourceKind: s.source_kind,
      startedAt: s.started_at,
      endedAt: s.ended_at ?? null,
      commits,
      // Filled per entry once bucket membership is known (see pushLane).
      textStyle: undefined,
      bucketKey: '',
      posInBucket: 0,
      bucketSize: 0,
      bulletStyle: { 'background-color': color, 'border-color': color },
    };
  };

  const lanes: TimelineLane[] = [];
  const sessionBuckets = new Map<string, Map<string, TimelineSessionEvent[]>>();
  let sessionCount = 0;
  const pushLane = (committer: string, category: string, rows: TimelineSessionRow[]) => {
    const entries = rows.sort((a, b) => a.started_at - b.started_at).map(toEvent);
    // Bucket by the same partition the lib applies via `aggregateBy` (the
    // lib groups on `aggregateFormat(parse(timestamp))` — the bound string
    // `formatAggBound` produces). Dense buckets (week/month views) would
    // make a card hold dozens of session rows, so only the first
    // SESSION_ITEMS_MAX render on the card; the rest sit behind a `+N…`
    // chip (recorded in `sessionBuckets`). The lib positions bullets at the
    // bucket bound, so dropping same-bucket entries moves nothing.
    const buckets = new Map<string, TimelineSessionEvent[]>();
    for (const ev of entries) {
      const key = formatAggBound(ev.startedAt, agg);
      const list = buckets.get(key);
      if (list) list.push(ev);
      else buckets.set(key, [ev]);
    }
    const laneBuckets = new Map<string, TimelineSessionEvent[]>();
    const shown: TimelineSessionEvent[] = [];
    for (const [key, list] of buckets) {
      laneBuckets.set(key, list);
      const overflow = list.length > SESSION_ITEMS_MAX;
      list.slice(0, SESSION_ITEMS_MAX).forEach((ev, i) => {
        ev.bucketKey = key;
        ev.posInBucket = i;
        ev.bucketSize = list.length;
        // The `+N…` sessions chip rides on the last shown item as an extra
        // line; reserve it so the lib's pre-callback height pass matches.
        const extraLines = overflow && i === SESSION_ITEMS_MAX - 1 ? 1 : 0;
        const minH = labelMinHeight(ev.commits.length, extraLines);
        ev.textStyle =
          minH !== undefined
            ? { display: 'block', 'min-height': minH }
            : undefined;
      });
      shown.push(...list.slice(0, SESSION_ITEMS_MAX));
    }
    sessionBuckets.set(committer, laneBuckets);
    sessionCount += entries.length;
    lanes.push({
      committer,
      category,
      categoryStyle: {
        color: committer === UNREGISTERED ? '#94a3b8' : committerColor(committer),
        'font-weight': '600',
      },
      entries: shown,
    });
  };

  for (const a of authors) {
    const rows = byCommitter.get(a.hash);
    if (rows) pushLane(a.hash, authorLabel(a), rows);
  }
  if (includeUnregistered) {
    const rows = byCommitter.get(UNREGISTERED);
    if (rows) pushLane(UNREGISTERED, 'unregistered', rows);
  }

  return { lanes, sessionCount, skippedUnregistered, sessionBuckets };
}
