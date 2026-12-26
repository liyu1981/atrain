import type { MemoryDatabase } from '~/db/sqlite';
import type { ArchiveCatalogs, RepoRef } from '~/hosts';
import type { RepoStore } from '~/storage/repoStore';
import { RepoStore as Store } from '~/storage/repoStore';
import { getFolderRecord } from '~/storage/handleStore';
import { isFolderRef } from '~/hosts/local';
import { openLocalArchive, syncRepo, type SyncProgress } from '~/sync/sync';
import { syncLocalRepo } from '~/sync/syncLocal';
import { initAtrainWasm } from '~/wasm/atrain';

export interface ActiveArchive {
  host: string;
  owner: string;
  repo: string;
  ref: string;
  /** Branch-initiated origin label from the cache meta, when present. */
  source?: string;
  key: string;
  store: RepoStore;
  db: MemoryDatabase;
  catalogs: ArchiveCatalogs | null;
  offline: boolean;
  lastSyncAt?: number;
}

export interface LocalArchiveResult {
  store: RepoStore;
  db: MemoryDatabase | null;
  catalogs: ArchiveCatalogs | null;
}

export function archiveKey(ref: RepoRef): string {
  return `${ref.host}/${ref.owner}/${ref.repo}@${ref.ref}`;
}

/** Open whatever is cached in OPFS for this repo (no network). */
export async function openLocal(ref: RepoRef): Promise<LocalArchiveResult> {
  await initAtrainWasm();
  return openLocalArchive(ref);
}

export interface SyncRunOptions {
  signal?: AbortSignal;
  onProgress?: (p: SyncProgress) => void;
}

/** Fetch catalogs/shards from the forge (or a local folder) and project them. */
export async function runSync(
  ref: RepoRef,
  opts: SyncRunOptions = {},
): Promise<ActiveArchive> {
  if (isFolderRef(ref.host)) {
    const record = await getFolderRecord(ref.repo);
    if (!record) {
      throw new Error(
        'this local folder is no longer registered — re-open it from the home page',
      );
    }
    const res = await syncLocalRepo(ref, record.handle, opts);
    const catalogs =
      (res.store.meta as unknown as { catalog?: ArchiveCatalogs }).catalog ?? null;
    return {
      host: ref.host,
      owner: ref.owner,
      repo: ref.repo,
      ref: ref.ref,
      source: res.store.meta.source,
      key: archiveKey(ref),
      store: res.store,
      db: res.db,
      catalogs,
      offline: true,
      lastSyncAt: res.store.meta.lastSyncAt,
    };
  }
  const res = await syncRepo(ref, opts);
  const catalogs =
    (res.store.meta as unknown as { catalog?: ArchiveCatalogs }).catalog ?? null;
  return {
    host: ref.host,
    owner: ref.owner,
    repo: ref.repo,
    ref: ref.ref,
    source: res.store.meta.source,
    key: archiveKey(ref),
    store: res.store,
    db: res.db,
    catalogs,
    offline: false,
    lastSyncAt: res.store.meta.lastSyncAt,
  };
}

/** Delete a cached repo from OPFS (evict). */
export async function evictRepo(ref: RepoRef): Promise<void> {
  await Store.delete(ref);
}
