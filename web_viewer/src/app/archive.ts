import type { MemoryDatabase } from '~/db/sqlite';
import type { ArchiveCatalogs, RepoRef } from '~/github/github';
import type { RepoStore } from '~/storage/repoStore';
import { RepoStore as Store, withRepoLock } from '~/storage/repoStore';
import { openLocalArchive, syncRepo, type SyncProgress } from '~/sync/sync';
import { initAtrainWasm } from '~/wasm/atrain';

export interface ActiveArchive {
  owner: string;
  repo: string;
  ref: string;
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

export function archiveKey(owner: string, repo: string, ref: string): string {
  return `${owner}/${repo}@${ref}`;
}

export function toActiveArchive(
  ref: RepoRef,
  local: LocalArchiveResult,
  offline: boolean,
): ActiveArchive | null {
  if (!local.db) return null;
  return {
    owner: ref.owner,
    repo: ref.repo,
    ref: ref.ref,
    key: archiveKey(ref.owner, ref.repo, ref.ref),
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
  return openLocalArchive(ref.owner, ref.repo, ref.ref);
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
    owner: ref.owner,
    repo: ref.repo,
    ref: ref.ref,
    key: archiveKey(ref.owner, ref.repo, ref.ref),
    store: res.store,
    db: res.db,
    catalogs,
    offline: false,
    lastSyncAt: res.store.meta.lastSyncAt,
  };
}

/** Delete a cached repo from OPFS (evict). */
export async function evictRepo(ref: RepoRef): Promise<void> {
  await Store.delete(ref.owner, ref.repo, ref.ref);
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
