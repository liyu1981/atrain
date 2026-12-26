// Sync a local atrain archive folder into OPFS (doc/local-repo-plan.md
// Phase 2). Sibling of syncRepo: same phase cards, same caching/projection
// pipeline, but the source is a FileSystemDirectoryHandle instead of GitHub.
// Differences from the forge path:
//   - shards are copied locally (no HTTP, no LFS redirect — but a pointer
//     file means the checkout lacks LFS content and fails loudly);
//   - a shard whose file hash changed in the folder is re-copied and
//     re-projected (removeProjectedShard first) instead of erroring;
//   - meta records the folder name and .git/HEAD branch for display.
import { initAtrainWasm, file_sha256 } from '../wasm/atrain';
import { MemoryDatabase } from '../db/sqlite';
import {
  ensureSchema,
  removeProjectedShard,
} from '../db/project';
import {
  assertNotLfsPointer,
  fetchLocalCatalogs,
  fetchLocalMediaIndex,
  readArchiveBytes,
  readFolderBranch,
  validateArchive,
} from '../hosts/local';
import { parseJsonl, type MediaIndexEntry, type RepoRef, type ShardIndexEntry } from '../hosts';
import { RepoStore, withRepoLock } from '../storage/repoStore';
import {
  ingestMediaIndex,
  openExistingDb,
  projectShardInto,
  runPool,
  type DownloadRow,
  type PhaseProgress,
  type SyncOptions,
  type SyncResult,
} from './sync';

/** How many shards to copy from the folder at the same time. */
const COPY_CONCURRENCY = 4;

/** Shards whose OPFS bytes are missing or fail hash verification. */
interface CopyTask {
  entry: ShardIndexEntry;
  /** True when the shard is already projected and must be replaced. */
  changed: boolean;
}

/**
 * Map raw folder-read failures to user-facing messages (phase 4): a revoked
 * permission and a full OPFS both deserve guidance, not a DOMException name.
 * Anything else passes through untouched.
 */
export function mapFolderSyncError(err: unknown): unknown {
  if (err instanceof DOMException) {
    if (err.name === 'NotAllowedError' || err.name === 'SecurityError') {
      return new Error(
        'permission to read the folder was denied or revoked — re-pick it from the home page',
      );
    }
    if (err.name === 'QuotaExceededError') {
      return new Error(
        'browser storage (OPFS) is full — evict a cached repo from the home page, then resync',
      );
    }
  }
  return err;
}

/**
 * Sync a local-folder atrain archive. `ref` is a folder ref
 * (`folderRepoRef(uid)`); `dir` is the picked directory handle with read
 * permission already granted (the caller owns the permission prompt).
 */
export async function syncLocalRepo(
  ref: RepoRef,
  dir: FileSystemDirectoryHandle,
  opts: SyncOptions = {},
): Promise<SyncResult> {
  const { signal, onProgress } = opts;
  await initAtrainWasm();

  // Phase cards: same shape as syncRepo so the progress UI is shared.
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

  try {
    await validateArchive(dir);
  } catch (err) {
    throw mapFolderSyncError(err);
  }

  const catalogPhase = startPhase('catalog', 'Reading archive catalogs', 1);
  emitAll('Reading archive catalogs…');
  const catalogs = await fetchLocalCatalogs(ref, dir, signal);
  // null means the archive has no media; a read error keeps the cache.
  let media: MediaIndexEntry[] | null = null;
  try {
    media = await fetchLocalMediaIndex(dir, signal);
  } catch (err) {
    if (signal?.aborted) throw err;
    console.warn('media index read failed; keeping the cached media table:', err);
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
    await ensureSchema(db);

    let skipped = 0;
    let appliedNow = 0;
    let dirty = false;

    // Pass 1 (local, cheap): classify shards. Unchanged-and-applied shards
    // are skipped; changed ones are re-copied and re-projected; the rest are
    // fresh. The copy queue holds everything not already byte-verified in OPFS.
    const pending: CopyTask[] = [];
    const toCopy: CopyTask[] = [];
    for (const entry of catalogs.index) {
      if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
      const prevHash = applied.get(entry.shard_id);
      let changed = false;
      if (prevHash !== undefined) {
        if (prevHash === entry.file_sha256) {
          skipped += 1;
          continue;
        }
        changed = true;
      }
      pending.push({ entry, changed });
      const cached = await store.loadShard(entry.shard_id);
      if (!cached || (entry.file_sha256 && file_sha256(cached) !== entry.file_sha256)) {
        if (cached) console.warn(`cached shard ${entry.shard_id} corrupted; re-copying`);
        toCopy.push({ entry, changed });
      }
    }

    // Phase 4: warn (non-fatal) when OPFS is nearly full before copying —
    // local shards duplicate the on-disk originals inside the browser cache.
    let storageTight = false;
    if (typeof navigator !== 'undefined' && navigator.storage?.estimate) {
      try {
        const est = await navigator.storage.estimate();
        if (est.quota && est.usage !== undefined && est.usage / est.quota > 0.9) {
          storageTight = true;
          console.warn('OPFS storage nearly full before local-folder sync');
        }
      } catch {
        // estimate() unsupported: skip the warning.
      }
    }

    // Pass 2: copy missing/changed shards from the folder (bounded). Source
    // bytes are LFS-guarded and hash-verified before the OPFS write.
    const active = new Map<string, DownloadRow>();
    const finished: DownloadRow[] = [];
    const shardsPhase =
      toCopy.length > 0 ? startPhase('shards', 'Copying shards', toCopy.length) : null;
    let copied = 0;
    if (shardsPhase) {
      await runPool(toCopy, COPY_CONCURRENCY, async (task) => {
        if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
        const { entry } = task;
        const row: DownloadRow = {
          shardId: entry.shard_id,
          path: entry.path,
          bytes: 0,
          totalBytes: entry.bytes || null,
          status: 'downloading',
        };
        active.set(entry.shard_id, row);
        shardsPhase.rows = [...finished, ...active.values()];
        emitAll(
          `Copying shards…${storageTight ? ' (storage nearly full)' : ''} (${copied}/${toCopy.length} done)`,
        );
        let ok = false;
        try {
          const bytes = await readLocalShard(dir, entry, (received) => {
            row.bytes = received;
          });
          row.status = 'verifying';
          if (entry.file_sha256 && file_sha256(bytes) !== entry.file_sha256) {
            throw new Error(
              `shard ${entry.shard_id} failed hash verification (expected ${entry.file_sha256})`,
            );
          }
          await store.saveShard(entry.shard_id, bytes);
          copied += 1;
          ok = true;
        } catch (err) {
          throw mapFolderSyncError(err);
        } finally {
          active.delete(entry.shard_id);
          row.status = ok ? 'done' : 'failed';
          finished.push(row);
          shardsPhase.rows = [...finished, ...active.values()];
          emitAll();
        }
      });
    }
    if (shardsPhase) {
      shardsPhase.done = toCopy.length;
      shardsPhase.status = 'done';
      emitAll();
    }

    // Pass 3: project pending shards sequentially (wa-sqlite + wasm state is
    // not concurrency-safe). Changed shards drop their old projection first.
    const projectPhase =
      pending.length > 0 ? startPhase('project', 'Projecting shards into query DB', pending.length) : null;
    let i = 0;
    for (const { entry, changed } of pending) {
      if (signal?.aborted) throw new DOMException('sync aborted', 'AbortError');
      const bytes = await store.loadShard(entry.shard_id);
      if (!bytes) {
        throw new Error(`shard ${entry.shard_id} missing from OPFS after copy`);
      }
      if (projectPhase) {
        projectPhase.shardId = entry.shard_id;
        emitAll();
      }
      if (changed) await removeProjectedShard(db, entry.shard_id);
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

    if (media !== null) {
      await ingestMediaIndex(db, media);
      await store.writeCatalog('media', media.map((e) => JSON.stringify(e)).join('\n') + '\n');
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
    store.meta.folderName = dir.name;
    // Display-only: a failed branch read must not fail the whole sync.
    store.meta.folderBranch = (await readFolderBranch(dir).catch(() => null)) ?? undefined;
    (store.meta as unknown as { catalog?: unknown }).catalog = catalogs;
    await store.saveMeta();

    for (const p of phases) p.status = 'done';
    emitAll('Sync complete');
    return {
      store,
      db,
      shardsApplied: appliedNow,
      shardsSkipped: skipped,
      totalShards: catalogs.index.length,
      totalSessions: catalogs.sessions.length,
    };
  });

  return result as SyncResult;
}

/** Read one shard from the folder, guarding against LFS pointer files. */
async function readLocalShard(
  dir: FileSystemDirectoryHandle,
  entry: ShardIndexEntry,
  onBytes: (received: number) => void,
): Promise<Uint8Array> {
  const bytes = await readArchiveBytes(dir, entry.path);
  if (!bytes) throw new Error(`shard ${entry.shard_id} not found in folder (expected ${entry.path})`);
  assertNotLfsPointer(bytes, entry.path);
  onBytes(bytes.byteLength);
  return bytes;
}