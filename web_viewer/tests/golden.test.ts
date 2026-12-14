// Golden test: projecting the real archive shards through atrain-wasm +
// wa-sqlite must produce the same query DB rows as the CLI's
// `atrain query rebuild`. Skips when the CLI binary has not been built.
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { DatabaseSync } from 'node:sqlite';
import { project_shard } from '../src/wasm/atrain';
import { applyProjectedShard, type ShardProjection } from '../src/db/project';
import { newTestDb, REPO_ROOT } from './helpers';

const CLI = path.join(REPO_ROOT, 'target', 'debug', 'atrain');
const hasCli = fs.existsSync(CLI);

function columns(db: DatabaseSync, table: string): string[] {
  return (db.prepare(`PRAGMA table_info(${table})`).all() as Array<{ name: string }>).map(
    (c) => c.name,
  );
}

function dumpTable(db: DatabaseSync, table: string, exclude: string[] = []): string[] {
  const cols = columns(db, table).filter((c) => !exclude.includes(c));
  const rows = db
    .prepare(`SELECT ${cols.join(', ')} FROM ${table} ORDER BY 1, 2`)
    .all() as Array<Record<string, unknown>>;
  return rows.map((r) => JSON.stringify(cols.map((c) => r[c])));
}

describe.skipIf(!hasCli)('golden: wasm+wa-sqlite projection vs CLI query db', () => {
  it('matches the CLI row-for-row for all shards', async () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'atrain-golden-'));
    fs.cpSync(path.join(REPO_ROOT, 'atrain'), path.join(tmp, 'atrain'), { recursive: true });
    const res = spawnSync(CLI, ['query', 'rebuild', '--repo', tmp], { encoding: 'utf8' });
    expect(res.status, res.stderr).toBe(0);
    const goldenPath = path.join(tmp, '.atrain', 'query.db');
    const golden = new DatabaseSync(goldenPath);

    const db = await newTestDb();
    const indexLines = fs
      .readFileSync(path.join(REPO_ROOT, 'atrain', 'atrain.index.jsonl'), 'utf8')
      .split('\n')
      .filter(Boolean)
      .map((l) => JSON.parse(l) as { shard_id: string; path: string; file_sha256: string });
    // Later lines win on duplicate shard ids, sorted by shard_id (dedupe_index).
    const byId = new Map(indexLines.map((e) => [e.shard_id, e]));
    const entries = [...byId.values()].sort((a, b) => a.shard_id.localeCompare(b.shard_id));
    for (const entry of entries) {
      const bytes = fs.readFileSync(path.join(tmp, entry.path));
      const projection = JSON.parse(project_shard(bytes)) as ShardProjection;
      expect(projection.shard.file_sha256).toBe(entry.file_sha256);
      await applyProjectedShard(db, projection, { path: entry.path, appliedAt: 1 });
    }

    const ourPath = path.join(tmp, 'ours.db');
    fs.writeFileSync(ourPath, db.exportBytes());
    await db.close();
    const ours = new DatabaseSync(ourPath);

    const tables: Array<[string, string[]]> = [
      // CLI's apply_shard records uncompressed_bytes = 0 (verify_shard_file
      // leaves it unset); we store the true size, so exclude it from parity.
      ['shards', ['applied_at', 'uncompressed_bytes']],
      ['sessions', ['imported_at']],
      ['session_events', []],
      ['messages', []],
      ['parts', []],
      ['parts_fts', []],
    ];
    for (const [table, exclude] of tables) {
      expect(dumpTable(ours, table, exclude), `table ${table} differs`).toEqual(
        dumpTable(golden, table, exclude),
      );
    }

    // Column layout of every projected table must match. (The CLI's
    // sqlite_master also carries annotation tables the read-only web viewer
    // does not create, and SQLite's own fts5 shadow tables.)
    for (const [table] of tables) {
      expect(columns(ours, table), `columns of ${table}`).toEqual(columns(golden, table));
    }

    golden.close();
    ours.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }, 120000);
});
