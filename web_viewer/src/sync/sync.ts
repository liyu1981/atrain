// Offline-first sync: fetch the atrain archive catalogs/shards from GitHub,
// cache shards in OPFS, project them through atrain-wasm into wa-sqlite, and
// persist the disposable query DB to OPFS. After one sync everything is
// readable offline from OPFS.
import { initAtrainWasm, file_sha256, project_shard } from '../wasm/atrain';
import { MemoryDatabase } from '../db/sqlite';
import {
  applyProjectedShard,
  checkSchemaVersion,
  ensureSchema,
  type ShardProjection,
} from '../db/project';
import {
  dedupeShardIndex,
  fetchCatalogs,
  fetchLfsOrRawFile,
  parseJsonl,
  type ArchiveCatalogs,
  type RepoRef,
  type ShardIndexEntry,
} from '../github/github';
import { RepoStore, withRepoLock } from '../storage/repoStore';

export interface SyncProgress {
  phase: 'catalog' | 'shards' | 'project' | 'save' | 'done';
  done: number;
  total: number;
  message?: string;
  shardId?: string;
}

export interface SyncOptions {
  signal?: AbortSignal;
  onProgress?: (p: SyncProgress) => void;
}

export interface SyncResult {
  store: RepoStore;
  db: MemoryDatabase;
  shardsApplied: number;
  shardsSkipped: number;
  totalShards: number;
  totalSessions: number;
}

async function openExistingDb(store: RepoStore): Promise<MemoryDatabase | null> {
  const bytes = await store.loadQueryDb();
  if (!bytes || bytes.byteLength === 0) return null;
  try {
    const db = await MemoryDatabase.create({ initialBytes: bytes });
    await checkSchemaVersion(db);
    return db;
  } catch (err) {
    console.warn('query.db unusable, will rebuild from shards:', err);
    return null;
  }
}

async function projectShardInto(
  db: MemoryDatabase,
  bytes: Uint8Array,
  entry: Pick<ShardIndexEntry, 'shard_id' | 'path' | 'file_sha256'>,
): Promise<void> {
  await initAtrainWasm();
  const actual = file_sha256(bytes);
  if (entry.file_sha256 && actual !== entry.file_sha256) {
    throw new Error(
      `shard ${entry.shard_id} hash mismatch: expected ${entry.file_sha256}, got ${actual}`,
    );
  }
  const projection = JSON.parse(project_shard(bytes)) as ShardProjection;
  await applyProjectedShard(db, projection, { path: entry.path });
}

/** Rebuild the disposable query DB from shards already cached in OPFS. */
export async function rebuildDbFromLocalShards(
  store: RepoStore,
  entries: ShardIndexEntry[],
): Promise<{ db: MemoryDatabase; applied: number; missing: string[] }> {
  const db = await MemoryDatabase.create();
  await ensureSchema(db);
  const sorted = dedupeShardIndex(entries);
  let applied = 0;
  const missing: string[] = [];
  for (const entry of sorted) {
    const bytes = await store.loadShard(entry.shard_id);
    if (!bytes) {
      missing.push(entry.shard_id);
      continue;
    }
    await projectShardInto(db, bytes, entry);
    applied += 1;
  }
  return { db, applied, missing };
}

/** Load the locally cached archive (no network). Rebuilds query.db if needed. */
export async function openLocalArchive(
  owner: string,
  repo: string,
  ref: string,
): Promise<{ store: RepoStore; db: MemoryDatabase | null; catalogs: ArchiveCatalogs | null }> {
  const store = await RepoStore.open(owner, repo, ref);
  const existing = await openExistingDb(store);
  const meta = store.meta as unknown as { catalog?: ArchiveCatalogs };
  let catalogs = meta.catalog ?? null;
  if (!catalogs) {
    const [indexText, sessionsText] = await Promise.all([
      store.readCatalog('index'),
      store.readCatalog('sessions'),
    ]);
    if (indexText) {
      catalogs = {
        ref: { owner, repo, ref },
        index: dedupeShardIndex(parseJsonl<ShardIndexEntry>(indexText)),
        sessions: sessionsText ? parseJsonl(sessionsText) : [],
        toml: await store.readCatalog('toml'),
        annotations: await store.readCatalog('annotations'),
      };
    }
  }
  if (existing) return { store, db: existing, catalogs };
  if (!catalogs) return { store, db: null, catalogs: null };
  const { db, applied } = await rebuildDbFromLocalShards(store, catalogs.index);
  if (applied === 0) {
    await db.close();
    return { store, db: null, catalogs };
  }
  await store.saveQueryDb(db.exportBytes());
  return { store, db, catalogs };
}

/** Sync a public GitHub atrain archive into OPFS and return the open DB. */
export async function syncRepo(
  ref: RepoRef,
  opts: SyncOptions = {},
): Promise<SyncResult> {
  const { signal, onProgress } = opts;
  await initAtrainWasm();
  onProgress?.({ phase: 'catalog', done: 0, total: 1, message: 'Fetching archive catalogs…' });
  const catalogs = await fetchCatalogs(ref, signal);

  const store = await RepoStore.open(ref.owner, ref.repo, ref.ref);
  const result = await withRepoLock(store.slug, async () => {
    let db = await openExistingDb(store);
    const appliedRows = db
      ? await db.query<{ shard_id: string; file_sha256: string }>(
          'SELECT shard_id, file_sha256 FROM shards',
        )
      : [];
    const applied = new Map(appliedRows.map((r) => [r.shard_id, r.file_sha256]));
    if (!db) {
      db = await MemoryDatabase.create();
      await ensureSchema(db);
    }

    let appliedNow = 0;
    let skipped = 0;
    const total = catalogs.index.length;
    let dirty = false;

    for (let i = 0; i < catalogs.index.length; i++) {
      if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
      const entry = catalogs.index[i];
      onProgress?.({
        phase: 'shards',
        done: i,
        total,
        shardId: entry.shard_id,
        message: `${entry.session_count} sessions, ${(entry.bytes / 1024 / 1024).toFixed(1)} MB`,
      });

      const prevHash = applied.get(entry.shard_id);
      if (prevHash !== undefined) {
        if (prevHash !== entry.file_sha256) {
          throw new Error(
            `shard ${entry.shard_id} changed in the archive (file hash differs); rebuild required`,
          );
        }
        skipped += 1;
        continue;
      }

      // Prefer the local OPFS shard (durable source of truth); fetch + verify
      // only when missing or corrupt.
      let bytes = await store.loadShard(entry.shard_id);
      if (bytes && entry.file_sha256 && file_sha256(bytes) !== entry.file_sha256) {
        console.warn(`cached shard ${entry.shard_id} corrupted; re-downloading`);
        bytes = null;
      }
      if (!bytes) {
        bytes = await fetchLfsOrRawFile(ref, entry.path, signal);
        if (entry.file_sha256 && file_sha256(bytes) !== entry.file_sha256) {
          throw new Error(
            `downloaded shard ${entry.shard_id} failed hash verification (expected ${entry.file_sha256})`,
          );
        }
        await store.saveShard(entry.shard_id, bytes);
      }

      onProgress?.({ phase: 'project', done: i, total, shardId: entry.shard_id });
      await projectShardInto(db, bytes, entry);
      applied.set(entry.shard_id, entry.file_sha256);
      appliedNow += 1;
      dirty = true;
    }

    if (dirty) {
      onProgress?.({ phase: 'save', done: total, total, message: 'Persisting query DB…' });
      await store.saveQueryDb(db.exportBytes());
    }
    await store.writeCatalog('index', catalogs.index.map((e) => JSON.stringify(e)).join('\n') + '\n');
    await store.writeCatalog(
      'sessions',
      catalogs.sessions.map((e) => JSON.stringify(e)).join('\n') + '\n',
    );
    if (catalogs.toml) await store.writeCatalog('toml', catalogs.toml);
    if (catalogs.annotations) await store.writeCatalog('annotations', catalogs.annotations);
    store.meta.lastSyncAt = Date.now();
    (store.meta as unknown as { catalog?: ArchiveCatalogs }).catalog = catalogs;
    await store.saveMeta();

    onProgress?.({ phase: 'done', done: total, total });
    return {
      store,
      db,
      shardsApplied: appliedNow,
      shardsSkipped: skipped,
      totalShards: total,
      totalSessions: catalogs.sessions.length,
    };
  });

  return result as SyncResult;
}
