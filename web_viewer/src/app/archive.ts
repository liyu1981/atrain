import type { MemoryDatabase } from '~/db/sqlite';
import type { ArchiveCatalogs, RepoRef } from '~/hosts';
import type { RepoStore } from '~/storage/repoStore';
import { RepoStore as Store, withRepoLock } from '~/storage/repoStore';
import { openLocalArchive, syncRepo, type SyncProgress } from '~/sync/sync';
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

export function toActiveArchive(
  ref: RepoRef,
  local: LocalArchiveResult,
  offline: boolean,
): ActiveArchive | null {
  if (!local.db) return null;
  return {
    host: ref.host,
    owner: ref.owner,
    repo: ref.repo,
    ref: ref.ref,
    source: local.store.meta.source,
    key: archiveKey(ref),
    store: local.store,
    db: local.db,
    catalogs: local.catalogs,
    offline,
    lastSyncAt: local.store.meta.lastSyncAt,
  };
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

/** Fetch catalogs/shards from GitHub and project into the query DB. */
export async function runSync(
  ref: RepoRef,
  opts: SyncRunOptions = {},
): Promise<ActiveArchive> {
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

/** Check whether another tab is currently syncing this repo. */
export async function isSyncingElsewhere(key: string): Promise<boolean> {
  const slug = key.replace('/', '__').replace('@', '@');
  const locks = (navigator as Navigator & { locks?: LockManager }).locks;
  if (!locks) return false;
  const result = await withRepoLock(
    slug,
    async () => 'acquired',
    { ifAvailable: true },
  );
  return result === null;
}

export { withRepoLock };
