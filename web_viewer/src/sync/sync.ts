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

/** One in-flight shard download, docker-pull style. */
export interface DownloadRow {
  shardId: string;
  path: string;
  /** Bytes received so far. */
  bytes: number;
  /** Expected bytes, or null when the size is unknown. */
  totalBytes: number | null;
  status: 'downloading' | 'verifying' | 'done' | 'failed';
}

export interface SyncProgress {
  phase: 'catalog' | 'shards' | 'project' | 'save' | 'done';
  done: number;
  total: number;
  message?: string;
  shardId?: string;
  /** Active parallel downloads while phase === 'shards'. */
  downloads?: DownloadRow[];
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

/** How many shards to fetch from GitHub at the same time. */
const DOWNLOAD_CONCURRENCY = 6;

/**
 * Run `worker` over `items` with at most `limit` in flight. Stops claiming new
 * items after the first failure (in-flight ones still settle) and rethrows it.
 */
async function runPool<T>(
  items: T[],
  limit: number,
  worker: (item: T) => Promise<void>,
): Promise<void> {
  let next = 0;
  let firstError: unknown = null;
  const runners = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (next < items.length && firstError === null) {
      const i = next++;
      try {
        await worker(items[i]);
      } catch (err) {
        if (firstError === null) firstError = err;
        return;
      }
    }
  });
  await Promise.all(runners);
  if (firstError !== null) throw firstError;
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

    // Pass 1 (local, cheap): classify shards. Already-applied shards are
    // skipped; cached-and-verified shards need no download; the rest go into
    // the download queue.
    const pending: ShardIndexEntry[] = [];
    const toFetch: ShardIndexEntry[] = [];
    for (const entry of catalogs.index) {
      if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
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
      pending.push(entry);
      // Prefer the local OPFS shard (durable source of truth); fetch + verify
      // only when missing or corrupt.
      const cached = await store.loadShard(entry.shard_id);
      if (!cached || (entry.file_sha256 && file_sha256(cached) !== entry.file_sha256)) {
        if (cached) console.warn(`cached shard ${entry.shard_id} corrupted; re-downloading`);
        toFetch.push(entry);
      }
    }

    // Pass 2: download missing shards in parallel (bounded). Hash verification
    // and the OPFS write happen inside the worker. Progress is emitted
    // docker-style: one row per in-flight download, throttled for byte ticks.
    const active = new Map<string, DownloadRow>();
    // Completed rows stay in the list (marked done/failed) so the banner
    // keeps a full receipt of what was downloaded.
    const finished: DownloadRow[] = [];
    const totalBytes = toFetch.reduce((sum, e) => sum + e.bytes, 0);
    let fetchedBytes = 0;
    let fetched = 0;
    let lastEmit = 0;
    let emitTimer: ReturnType<typeof setTimeout> | null = null;
    const emitDownloads = (force: boolean) => {
      const now = Date.now();
      if (!force && now - lastEmit < 100) {
        if (!emitTimer) {
          emitTimer = setTimeout(() => {
            emitTimer = null;
            emitDownloads(true);
          }, 100);
        }
        return;
      }
      lastEmit = now;
      const activeReceived = [...active.values()].reduce((sum, d) => sum + d.bytes, 0);
      onProgress?.({
        phase: 'shards',
        done: Math.min(fetchedBytes + activeReceived, totalBytes),
        total: totalBytes,
        message: `Downloading shards… (${fetched}/${toFetch.length} done)`,
        downloads: [...finished, ...active.values()],
      });
    };
    try {
      await runPool(toFetch, DOWNLOAD_CONCURRENCY, async (entry) => {
        if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
        const row: DownloadRow = {
          shardId: entry.shard_id,
          path: entry.path,
          bytes: 0,
          totalBytes: entry.bytes || null,
          status: 'downloading',
        };
        active.set(entry.shard_id, row);
        emitDownloads(true);
        let ok = false;
        try {
          const bytes = await fetchLfsOrRawFile(ref, entry.path, signal, (received, total) => {
            row.bytes = received;
            if (total !== null) row.totalBytes = total;
            emitDownloads(false);
          });
          row.status = 'verifying';
          emitDownloads(true);
          if (entry.file_sha256 && file_sha256(bytes) !== entry.file_sha256) {
            throw new Error(
              `downloaded shard ${entry.shard_id} failed hash verification (expected ${entry.file_sha256})`,
            );
          }
          await store.saveShard(entry.shard_id, bytes);
          fetchedBytes += row.totalBytes ?? bytes.byteLength;
          fetched += 1;
          ok = true;
        } finally {
          active.delete(entry.shard_id);
          row.status = ok ? 'done' : 'failed';
          finished.push(row);
          emitDownloads(true);
        }
      });
    } finally {
      if (emitTimer) clearTimeout(emitTimer);
    }

    // Pass 3: project shards into the query DB sequentially (wa-sqlite +
    // wasm state is not concurrency-safe); reads now come from OPFS.
    let i = 0;
    for (const entry of pending) {
      if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
      const bytes = await store.loadShard(entry.shard_id);
      if (!bytes) {
        throw new Error(`shard ${entry.shard_id} missing from OPFS after sync`);
      }
      onProgress?.({ phase: 'project', done: i, total, shardId: entry.shard_id });
      await projectShardInto(db, bytes, entry);
      applied.set(entry.shard_id, entry.file_sha256);
      appliedNow += 1;
      dirty = true;
      i += 1;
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
