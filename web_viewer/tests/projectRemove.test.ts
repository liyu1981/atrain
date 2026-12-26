import { describe, expect, it } from 'vitest';
import { project_shard } from '../src/wasm/atrain';
import { applyProjectedShard, removeProjectedShard, type ShardProjection } from '../src/db/project';
import { REPO_ROOT, newTestDb, SHARDS } from './helpers';
import fs from 'node:fs';
import path from 'node:path';

function loadProjection(rel: string): { projection: ShardProjection; bytes: Uint8Array } {
  const bytes = fs.readFileSync(path.join(REPO_ROOT, rel));
  return { projection: JSON.parse(project_shard(bytes)) as ShardProjection, bytes };
}

describe('removeProjectedShard', () => {
  it('removes every row a shard contributed and allows re-application', async () => {
    const db = await newTestDb();
    const rel = SHARDS[0];
    const { projection, bytes } = loadProjection(rel);
    const shardId = projection.shard.shard_id;

    const first = await applyProjectedShard(db, projection, { path: rel, appliedAt: 1 });
    expect(first.outcome).toBe('applied');
    const count = async (sql: string) => (await db.query<{ n: number }>(sql))[0].n;
    expect(await count('SELECT COUNT(*) AS n FROM shards')).toBe(1);
    expect(await count('SELECT COUNT(*) AS n FROM sessions')).toBeGreaterThan(0);
    expect(await count('SELECT COUNT(*) AS n FROM session_events')).toBeGreaterThan(0);
    expect(await count('SELECT COUNT(*) AS n FROM messages')).toBeGreaterThan(0);
    expect(await count('SELECT COUNT(*) AS n FROM parts')).toBeGreaterThan(0);
    expect(await count('SELECT COUNT(*) AS n FROM parts_fts')).toBeGreaterThan(0);

    await removeProjectedShard(db, shardId);
    for (const table of ['shards', 'sessions', 'session_events', 'messages', 'parts', 'parts_fts']) {
      expect(await count(`SELECT COUNT(*) AS n FROM ${table}`), table).toBe(0);
    }

    // Re-applying the same shard after removal must succeed as fresh (not
    // 'already_applied'), which also proves the FTS rows were really gone.
    const again = await applyProjectedShard(db, projection, { path: rel, appliedAt: 2 });
    expect(again.outcome).toBe('applied');
    expect(await count('SELECT COUNT(*) AS n FROM shards')).toBe(1);

    // Removing an unknown shard is a no-op.
    await removeProjectedShard(db, 'no-such-shard');
    expect(await count('SELECT COUNT(*) AS n FROM shards')).toBe(1);
    void bytes;
  });
});