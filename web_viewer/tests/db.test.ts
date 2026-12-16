import { describe, expect, it } from 'vitest';
import { file_sha256, project_shard } from '../src/wasm/atrain';
import { applyProjectedShard, type ShardProjection } from '../src/db/project';
import { getOverview, getSession, listSessions, sanitizeFtsQuery, searchParts, getStats } from '../src/db/queries';
import { REPO_ROOT, newTestDb, SHARDS } from './helpers';
import fs from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import path from 'node:path';

const firstShardPath = path.join(REPO_ROOT, SHARDS[0]);

function loadShard(rel: string, fullPath = firstShardPath) {
  const bytes = fs.readFileSync(fullPath);
  expect(file_sha256(bytes)).toMatch(/^[0-9a-f]{64}$/);
  const projection = JSON.parse(project_shard(bytes)) as ShardProjection;
  return { projection, bytes, rel };
}

describe('projection into wa-sqlite', () => {
  it('projects the real archive shard and mirrors CLI query db rows', async () => {
    const db = await newTestDb();
    const { projection, bytes, rel } = loadShard(SHARDS[0]);
    const t0 = Date.now();
    const report = await applyProjectedShard(db, projection, { path: rel, appliedAt: 1 });
    console.log('apply ms', Date.now() - t0);
    expect(report.outcome).toBe('applied');
    expect(report.duplicate_sessions).toEqual([]);

    // Re-applying the same shard is a no-op.
    const again = await applyProjectedShard(db, projection, { path: rel, appliedAt: 1 });
    expect(again.outcome).toBe('already_applied');

    const overview = await getOverview(db);
    console.log('overview', overview);
    expect(overview.shardCount).toBe(1);
    expect(overview.sessionCount).toBe(projection.sessions.length);
    expect(overview.messageCount).toBe(projection.messages.length);

    expect(bytes.length).toBeGreaterThan(0);
    await db.close();
  });

  it('search mirrors the CLI FTS5 query (snippet + bm25 + filters)', async () => {
    const db = await newTestDb();
    const { projection } = loadShard(SHARDS[0]);
    await applyProjectedShard(db, projection, { path: SHARDS[0], appliedAt: 1 });
    const sid = projection.sessions[0].id;

    const all = await searchParts(db, { query: '*', limit: 5000, session_id: sid });
    expect(all.length).toBeGreaterThan(0);
    const toolHits = await searchParts(db, {
      query: '*',
      kind: 'tool_call',
      session_id: sid,
      limit: 1000,
    });
    expect(toolHits.length).toBe(all.filter((h) => h.kind === 'tool_call').length);

    // Pick a word from a text part and search it.
    const textRow = (await db.query<{ text: string }>(
      "SELECT text FROM parts WHERE session_id = ? AND kind = 'text' AND text IS NOT NULL AND text != '' LIMIT 1",
      [sid],
    ))[0];
    const word = (textRow.text.match(/[A-Za-z]{4,}/) ?? ['hello'])[0];
    const hits = await searchParts(db, { query: word, session_id: sid, limit: 100 });
    expect(hits.length).toBeGreaterThan(0);
    expect(hits[0].snippet).toContain('[');
    expect(typeof hits[0].rank).toBe('number');
    await db.close();
  });

  it('stats and filters work', async () => {
    const db = await newTestDb();
    const { projection } = loadShard(SHARDS[0]);
    await applyProjectedShard(db, projection, { path: SHARDS[0], appliedAt: 1 });
    const stats = await getStats(db);
    expect(stats.bySource.length).toBeGreaterThan(0);
    expect(stats.byDay.length).toBeGreaterThan(0);
    const filtered = await listSessions(db, { filter: { source_kind: 'pig' }, limit: 500 });
    expect(filtered.total).toBe(7);
    await db.close();
  });
});

describe('search query sanitizing', () => {
  it('quotes tokens so FTS5 treats input as literal words', () => {
    expect(sanitizeFtsQuery('sk-or-')).toBe('"sk-or-"');
    expect(sanitizeFtsQuery('hello world')).toBe('"hello" "world"');
    expect(sanitizeFtsQuery('pre*')).toBe('"pre"*');
    expect(sanitizeFtsQuery('a "b" c')).toBe('"a" """b""" "c"');
  });

  it('searches dash-containing tokens without FTS syntax errors', async () => {
    const db = await newTestDb();
    const { projection } = loadShard(SHARDS[0]);
    await applyProjectedShard(db, projection, { path: SHARDS[0], appliedAt: 1 });
    // A raw `sk-or-` used to make FTS5 fail with a column error.
    const hits = await searchParts(db, { query: 'sk-or-', limit: 10 });
    expect(Array.isArray(hits)).toBe(true);
    await db.close();
  });
});
