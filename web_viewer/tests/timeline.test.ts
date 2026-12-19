// Timeline data layer: the pure lane builder + the sessions/committer query
// against a projected real shard.
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { project_shard } from '../src/wasm/atrain';
import { applyProjectedShard, type ShardProjection } from '../src/db/project';
import { getTimelineSessions } from '../src/db/queries';
import {
  buildTimelineData,
  committerColor,
  formatAggBound,
  formatEventTimestamp,
  labelMinHeight,
  truncateTitle,
  TITLE_MAX,
  UNREGISTERED,
  type TimelineSessionRow,
} from '../src/app/timeline';
import type { AuthorEntry } from '../src/app/authors';
import { REPO_ROOT, newTestDb, SHARDS } from './helpers';

const AUTHORS: AuthorEntry[] = [
  { name: 'Ann', email: 'ann@example.com', hash: 'aaaaaaaa' },
  { name: 'Bob', email: 'bob@example.com', hash: 'bbbbbbbb' },
];

function session(id: string, over: Partial<TimelineSessionRow> = {}): TimelineSessionRow {
  return {
    id,
    title: `session ${id}`,
    source_kind: 'pi',
    started_at: 1_700_000_000_000,
    ended_at: null,
    committer: 'aaaaaaaa',
    ...over,
  };
}

describe('buildTimelineData', () => {
  it('groups sessions into author-ordered lanes and skips unregistered by default', () => {
    const result = buildTimelineData({
      sessions: [
        session('s-bob', { committer: 'bbbbbbbb' }),
        session('s-ann'),
        session('s-unreg', { committer: 'cccccccc' }),
        session('s-nocommitter', { committer: null }),
      ],
      mentions: [],
      authors: AUTHORS,
    });
    expect(result.lanes.map((l) => l.committer)).toEqual(['aaaaaaaa', 'bbbbbbbb']);
    expect(result.lanes[0].category).toBe('Ann <ann@example.com> (aaaaaaa)');
    expect(result.lanes[0].entries.map((e) => e.id)).toEqual(['s-ann']);
    expect(result.sessionCount).toBe(2);
    expect(result.skippedUnregistered).toBe(2);
  });

  it('adds a trailing unregistered lane when requested', () => {
    const result = buildTimelineData({
      sessions: [session('s-unreg', { committer: 'cccccccc' }), session('s-ann')],
      mentions: [],
      authors: AUTHORS,
      includeUnregistered: true,
    });
    expect(result.lanes.map((l) => l.committer)).toEqual(['aaaaaaaa', UNREGISTERED]);
    expect(result.skippedUnregistered).toBe(0);
    expect(result.sessionCount).toBe(2);
  });

  it('attaches deduped commit refs with subject fallback', () => {
    const result = buildTimelineData({
      sessions: [session('s-ann')],
      mentions: [
        { session: 's-ann', sha: 'deadbeef1234' },
        { session: 's-ann', sha: 'deadbeef1234' }, // duplicate
        { session: 's-ann', sha: 'cafe' }, // no meta -> sha7 subject
        { session: 'other', sha: 'deadbeef1234' },
      ],
      commitMeta: new Map([['deadbeef1234', { subject: 'fix it', date: '2026-12-01' }]]),
      authors: AUTHORS,
    });
    const ev = result.lanes[0].entries[0];
    expect(ev.commits).toEqual([
      { sha: 'deadbeef1234', subject: 'fix it', date: '2026-12-01' },
      { sha: 'cafe', subject: 'cafe', date: null },
    ]);
    // Commit-bearing entries reserve their decorated label height so the
    // lib's layout pass (which runs before the render callback) measures the
    // final box: 2 commits -> 2 lines of 16px + 16px title + 1px gap.
    expect(ev.textStyle).toEqual({ display: 'block', 'min-height': '69px' });
  });

  it('shapes entries for the d3-milestones default mapping', () => {
    const result = buildTimelineData({
      sessions: [
        session('late', { started_at: 1_700_003_600_000, title: null, source_kind: 'opencode' }),
        session('early', { started_at: 1_700_000_000_000 }),
      ],
      mentions: [],
      authors: AUTHORS,
    });
    const entries = result.lanes[0].entries;
    expect(entries.map((e) => e.id)).toEqual(['early', 'late']); // sorted by time
    expect(entries[0].text).toBe('pi · session early');
    expect(entries[1].text).toBe('opencode · (untitled)');
    expect(entries[0].title).toBe('session early');
    expect(entries[0].timestamp).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    // No commits -> single-line label, no reserved height.
    expect(entries[0].textStyle).toBeUndefined();
    expect(entries[0].bulletStyle['background-color']).toBeTruthy();
    expect(result.lanes[0].categoryStyle['font-weight']).toBe('600');
  });

  it('truncates long titles with an ellipsis', () => {
    const long = 'x'.repeat(TITLE_MAX + 50);
    const result = buildTimelineData({
      sessions: [session('s-long', { title: long })],
      mentions: [],
      authors: AUTHORS,
    });
    const ev = result.lanes[0].entries[0];
    expect(ev.title.length).toBe(TITLE_MAX);
    expect(ev.title.endsWith('…')).toBe(true);
    expect(truncateTitle('short')).toBe('short');
    // Whitespace is collapsed before measuring; slice keeps max-1 chars.
    expect(truncateTitle(' a  b\nc ', 3)).toBe('a…');
  });

  it('truncates dense buckets and records the full lists for the dialog', () => {
    // Five sessions spread over hours but inside one month bucket.
    const base = new Date(2026, 11, 10, 9, 0, 0).getTime();
    const sessions = [0, 1, 2, 3, 4].map((i) =>
      session(`s-${i}`, { started_at: base + i * 3_600_000 }),
    );
    const result = buildTimelineData({
      sessions,
      mentions: [],
      authors: AUTHORS,
      agg: 'month',
    });
    const lane = result.lanes[0];
    // Only the first SESSION_ITEMS_MAX render on the card…
    expect(lane.entries.map((e) => e.id)).toEqual(['s-0', 's-1', 's-2']);
    // …but the count and the dialog index keep everything.
    expect(result.sessionCount).toBe(5);
    const monthKey = formatAggBound(base, 'month');
    const full = result.sessionBuckets.get('aaaaaaaa')?.get(monthKey);
    expect(full?.map((e) => e.id)).toEqual(['s-0', 's-1', 's-2', 's-3', 's-4']);
    // Bucket metadata + the overflow line reserved on the last shown item.
    expect(lane.entries[0]).toMatchObject({ posInBucket: 0, bucketSize: 5 });
    expect(lane.entries[0].textStyle).toBeUndefined();
    const last = lane.entries[2];
    expect(last.posInBucket).toBe(2);
    expect(last.bucketKey).toBe(monthKey);
    // No commits + one reserved `+N…` sessions line.
    expect(last.textStyle).toEqual({ display: 'block', 'min-height': '53px' });
  });

  it('keeps every session on the card when a bucket fits', () => {
    const base = new Date(2026, 11, 10, 9, 0, 0).getTime();
    const result = buildTimelineData({
      sessions: [0, 1, 2].map((i) =>
        session(`s-${i}`, { started_at: base + i * 3_600_000 }),
      ),
      mentions: [],
      authors: AUTHORS,
      agg: 'month',
    });
    const lane = result.lanes[0];
    expect(lane.entries.map((e) => e.id)).toEqual(['s-0', 's-1', 's-2']);
    // No overflow -> no reserved extra line, no chip metadata needed.
    for (const ev of lane.entries) expect(ev.textStyle).toBeUndefined();
    expect(result.sessionBuckets.get('aaaaaaaa')?.get(formatAggBound(base, 'month'))).toHaveLength(3);
  });

  it('labelMinHeight reserves one line per shown commit (+ overflow line)', () => {
    // +20px reserves the label card's top/bottom padding (see CARD_PADDING_PX).
    expect(labelMinHeight(0)).toBeUndefined();
    expect(labelMinHeight(1)).toBe('53px'); // title + 1 commit line
    expect(labelMinHeight(3)).toBe('85px'); // title + 3 commit lines
    expect(labelMinHeight(4)).toBe('101px'); // + `+N…` line (3 chips + more)
    expect(labelMinHeight(9)).toBe('101px'); // capped at 3 chips + more
    // extraLines reserves block lines the render callback appends (the
    // `+N…` sessions chip on a truncated bucket's last shown item).
    expect(labelMinHeight(0, 1)).toBe('53px');
    expect(labelMinHeight(2, 1)).toBe('85px');
  });

  it('formatAggBound emits lib-parseable strings per aggregation', () => {
    const ms = new Date(2026, 11, 19, 13, 45, 7).getTime();
    expect(formatAggBound(ms, 'second')).toBe('2026-12-19 13:45:07');
    expect(formatAggBound(ms, 'minute')).toBe('2026-12-19 13:45');
    expect(formatAggBound(ms, 'hour')).toBe('2026-12-19 13:00');
    expect(formatAggBound(ms, 'day')).toBe('2026-12-19');
    expect(formatAggBound(ms, 'month')).toBe('2026-12');
    // Week is Monday-first, 00 before the year's first Monday.
    expect(formatAggBound(ms, 'week')).toMatch(/^2026 week \d{2}$/);
  });

  it('committerColor is stable and hsl-shaped', () => {
    expect(committerColor('aaaaaaaa')).toBe(committerColor('aaaaaaaa'));
    expect(committerColor('aaaaaaaa')).toMatch(/^hsl\(\d{1,3} 62% 52%\)$/);
  });

  it('formatEventTimestamp round-trips local components', () => {
    const ms = new Date(2026, 11, 19, 13, 45, 7).getTime();
    expect(formatEventTimestamp(ms)).toBe('2026-12-19 13:45:07');
  });
});

describe('getTimelineSessions against a projected real shard', () => {
  it('returns sessions with committer attribution from the shard path', async () => {
    const db = await newTestDb();
    const bytes = fs.readFileSync(path.join(REPO_ROOT, SHARDS[0]));
    const projection = JSON.parse(project_shard(bytes)) as ShardProjection;
    await applyProjectedShard(db, projection, { path: SHARDS[0], appliedAt: 1 });

    const rows = await getTimelineSessions(db);
    expect(rows.length).toBe(projection.sessions.length);
    // The fixture shard lives under a committer directory, so every session
    // carries one; and rows come back time-ordered.
    for (const r of rows) expect(r.committer).toBeTruthy();
    for (let i = 1; i < rows.length; i++) {
      expect(rows[i].started_at >= rows[i - 1].started_at).toBe(true);
    }
    await db.close();
  });
});
