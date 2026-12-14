import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { initAtrainWasm } from '../src/wasm/atrain';
import { MemoryDatabase } from '../src/db/sqlite';
import { applyProjectedShard, type ShardProjection } from '../src/db/project';
import { ensureSchema } from '../src/db/project';

export const REPO_ROOT = fileURLToPath(new URL('../../', import.meta.url));
export const ARCHIVE_DIR = `${REPO_ROOT}atrain`;

export function readAsset(rel: string): Uint8Array {
  return fs.readFileSync(rel);
}

let wasmReady: Promise<unknown> | null = null;
export function initWasmForTests(): Promise<unknown> {
  if (!wasmReady) {
    wasmReady = initAtrainWasm(
      fs.readFileSync(new URL('../src/wasm/pkg/atrain_wasm_bg.wasm', import.meta.url)),
    );
  }
  return wasmReady;
}

export async function newTestDb(): Promise<MemoryDatabase> {
  await initWasmForTests();
  const sqliteWasmBytes = fs.readFileSync(
    new URL('../vendor/wa-sqlite/dist/wa-sqlite-async.wasm', import.meta.url),
  );
  const db = await MemoryDatabase.create({ sqliteWasmBytes });
  await ensureSchema(db);
  return db;
}

export const SHARDS = [
  'atrain/shards/8c74fff3/2026/12/46627af5-32c9-516e-bf65-35aacd68780c.jsonl.zst',
] as const;
