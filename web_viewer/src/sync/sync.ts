// Offline-first sync: fetch the atrain archive catalogs/shards from GitHub,
// cache shards in OPFS, project them through atrain-wasm into wa-sqlite, and
// persist the disposable query DB to OPFS. After one sync everything is
// readable offline from OPFS.
import { initAtrainWasm, file_sha256, project_shard } from '../wasm/atrain';
import { MemoryDatabase, withTransaction } from '../db/sqlite';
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
  fetchRawText,
  normalizeSessionCatalogEntry,
  parseJsonl,
  MEDIA_INDEX_PATH,
  type ArchiveCatalogs,
  type MediaIndexEntry,
  type RepoRef,
  type ShardIndexEntry,
} from '../hosts';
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

/** One phase card: labeled sub-progress within a sync run. Cards are kept
 * (marked done) instead of disappearing when the phase finishes. */
export interface PhaseProgress {
  id: 'catalog' | 'shards' | 'project' | 'save';
  label: string;
  done: number;
  total: number;
  status: 'running' | 'done';
  message?: string;
  /** Per-shard download rows (kept after completion). */
  rows?: DownloadRow[];
  /** Shard currently being projected (project phase). */
  shardId?: string;
}

export interface SyncProgress {
  /** Phases started so far, in order. */
  phases: PhaseProgress[];
  overallDone: number;
  overallTotal: number;
  message?: string;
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

export async function openExistingDb(store: RepoStore): Promise<MemoryDatabase | null> {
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

export async function projectShardInto(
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
  // Re-ingest the media index from the OPFS catalog cache (it is not part
  // of any shard, so the rebuild would otherwise lose it).
  const mediaText = await store.readCatalog('media');
  if (mediaText) await ingestMediaIndex(db, parseJsonl<MediaIndexEntry>(mediaText));
  return { db, applied, missing };
}

/** Load the locally cached archive (no network). Rebuilds query.db if needed. */
export async function openLocalArchive(
  ref: RepoRef,
): Promise<{ store: RepoStore; db: MemoryDatabase | null; catalogs: ArchiveCatalogs | null }> {
  const store = await RepoStore.open(ref);
  const existing = await openExistingDb(store);
  const meta = store.meta as unknown as { catalog?: ArchiveCatalogs };
  let catalogs = meta.catalog
    ? { ...meta.catalog, sessions: meta.catalog.sessions.map(normalizeSessionCatalogEntry) }
    : null;
  if (!catalogs) {
    const [indexText, sessionsText] = await Promise.all([
      store.readCatalog('index'),
      store.readCatalog('sessions'),
    ]);
    if (indexText) {
      catalogs = {
        ref,
        index: dedupeShardIndex(parseJsonl<ShardIndexEntry>(indexText)),
        sessions: sessionsText
          ? parseJsonl<ArchiveCatalogs['sessions'][number]>(sessionsText).map(
              normalizeSessionCatalogEntry,
            )
          : [],
        toml: await store.readCatalog('toml'),
        annotations: await store.readCatalog('annotations'),
      };
    }
  }
  if (existing) {
    // Idempotent: adds the web-only `media` table to pre-existing v3 caches.
    await ensureSchema(existing);
    return { store, db: existing, catalogs };
  }
  if (!catalogs) return { store, db: null, catalogs: null };
  const { db, applied } = await rebuildDbFromLocalShards(store, catalogs.index);
  if (applied === 0) {
    await db.close();
    return { store, db: null, catalogs };
  }
  await store.saveQueryDb(db.exportBytes());
  return { store, db, catalogs };
}

/**
 * Replace the projected `media` table with the archive's media index
 * (`media.index.jsonl`). Idempotent: a fresh DELETE + INSERT per sync, so
 * the table always mirrors the archive even when no new shards landed.
 */
export async function ingestMediaIndex(
  db: MemoryDatabase,
  entries: MediaIndexEntry[],
): Promise<number> {
  await ensureSchema(db);
  await withTransaction(db, async () => {
    await db.exec('DELETE FROM media');
    const insert = await db.prepare(
      'INSERT INTO media (id, media_type, raw_size, pack, offset, length) VALUES (?, ?, ?, ?, ?, ?)',
    );
    try {
      for (const e of entries) {
        await insert.run([e.id, e.media_type, e.raw_size, e.pack, e.offset, e.length]);
      }
    } finally {
      insert.finalize();
    }
  });
  return entries.length;
}

/** How many shards to fetch from GitHub at the same time. */
const DOWNLOAD_CONCURRENCY = 6;

/**
 * Run `worker` over `items` with at most `limit` in flight. Stops claiming new
 * items after the first failure (in-flight ones still settle) and rethrows it.
 */
export async function runPool<T>(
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
  // Phase cards: created when a phase starts, kept (marked done) afterwards.
  const phases: PhaseProgress[] = [];
  const emitAll = (message?: string) => {
    onProgress?.({
      phases: phases.map((p) => ({ ...p })),
      overallDone: phases.reduce((s, p) => s + Math.min(p.done, p.total), 0),
      overallTotal: phases.reduce((s, p) => s + p.total, 0),
      message,
    });
  };
  const startPhase = (id: PhaseProgress['id'], label: string, total: number) => {
    const p: PhaseProgress = { id, label, done: 0, total, status: 'running' };
    phases.push(p);
    return p;
  };

  const catalogPhase = startPhase('catalog', 'Fetching archive catalogs', 1);
  emitAll('Fetching archive catalogs…');
  const catalogs = await fetchCatalogs(ref, signal);
  // The media index is small and always fetched: image refs resolve offline
  // from the projected `media` table. `null` means the archive has no media
  // (404, e.g. store_images = "none"); a transport error keeps the cache.
  let mediaText: string | null = null;
  try {
    mediaText = await fetchRawText(ref, MEDIA_INDEX_PATH, signal);
  } catch (err) {
    if (signal?.aborted) throw err;
    console.warn('media index fetch failed; keeping the cached media table:', err);
  }
  catalogPhase.done = 1;
  catalogPhase.status = 'done';

  const store = await RepoStore.open(ref);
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
    }
    // Idempotent: adds the web-only `media` table to pre-existing v3 caches.
    await ensureSchema(db);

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
    const shardsPhase =
      toFetch.length > 0 ? startPhase('shards', 'Downloading shards', toFetch.length) : null;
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
      if (shardsPhase) {
        shardsPhase.done = fetched;
        shardsPhase.rows = [...finished, ...active.values()];
      }
      emitAll(`Downloading shards… (${fetched}/${toFetch.length} done)`);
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
    if (shardsPhase) {
      shardsPhase.done = toFetch.length;
      shardsPhase.status = 'done';
      emitAll();
    }

    // Pass 3: project shards into the query DB sequentially (wa-sqlite +
    // wasm state is not concurrency-safe); reads now come from OPFS.
    const projectPhase =
      pending.length > 0
        ? startPhase('project', 'Projecting shards into query DB', pending.length)
        : null;
    let i = 0;
    for (const entry of pending) {
      if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
      const bytes = await store.loadShard(entry.shard_id);
      if (!bytes) {
        throw new Error(`shard ${entry.shard_id} missing from OPFS after sync`);
      }
      if (projectPhase) {
        projectPhase.shardId = entry.shard_id;
        emitAll();
      }
      await projectShardInto(db, bytes, entry);
      applied.set(entry.shard_id, entry.file_sha256);
      appliedNow += 1;
      dirty = true;
      i += 1;
      if (projectPhase) {
        projectPhase.done = i;
        emitAll();
      }
    }

    if (mediaText !== null) {
      await ingestMediaIndex(db, parseJsonl<MediaIndexEntry>(mediaText));
      await store.writeCatalog('media', mediaText);
      dirty = true;
    }

    if (dirty) {
      const savePhase = startPhase('save', 'Persisting query DB', 1);
      emitAll('Persisting query DB…');
      await store.saveQueryDb(db.exportBytes());
      savePhase.done = 1;
      savePhase.status = 'done';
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

    for (const p of phases) p.status = 'done';
    emitAll('Sync complete');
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
