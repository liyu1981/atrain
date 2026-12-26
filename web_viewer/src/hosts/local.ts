// Local-folder archive source (doc/local-repo-plan.md): the atrain archive is
// read straight from a user-picked directory via the File System Access API —
// no network, no forge. Everything here works on a live
// `FileSystemDirectoryHandle`; identity/persistence lives in the handle
// registry (storage/handleStore.ts) and the cache in storage/repoStore.ts.
import {
  dedupeShardIndex,
  normalizeSessionCatalogEntry,
  parseJsonl,
  parseLfsPointer,
  MEDIA_INDEX_PATH,
  type ArchiveCatalogs,
  type MediaIndexEntry,
  type SessionCatalogEntry,
  type ShardIndexEntry,
} from './common';
import type { RepoRef } from './types';

/** Host token for folder-backed repos (doc/local-repo-plan.md L2). */
export const FOLDER_HOST = 'folder';

/** The Git LFS pointer magic; a pointer where content belongs means the
 * folder was checked out without `git lfs pull`. */
const LFS_POINTER_PREFIX = 'version https://git-lfs.github.com/spec/v1';

/** True when `host` names a local-folder repo. */
export function isFolderRef(host: string): boolean {
  return host === FOLDER_HOST;
}

/**
 * Synthetic ref for a local folder. The minted uid is the real identity
 * (`owner` and `repo` both carry it so the URL form `folder/<uid>` round-trips
 * through canonicalRepoParam); `ref` is pinned to 'HEAD' because a folder has
 * no forge refs — the working tree *is* the state.
 */
export function folderRepoRef(uid: string): RepoRef {
  return { host: FOLDER_HOST, owner: uid, repo: uid, ref: 'HEAD' };
}

/** Throws a user-facing error when the folder is not an atrain archive.
 *  Only "missing entry" counts as not-an-archive; permission revocations and
 *  moved folders rethrow so the sync can report them accurately. */
export async function validateArchive(dir: FileSystemDirectoryHandle): Promise<void> {
  const missing = (err: unknown) =>
    err instanceof DOMException && err.name === 'NotFoundError';
  const sub = await dir.getDirectoryHandle('atrain').catch((err) => {
    if (missing(err)) return null;
    throw err;
  });
  if (!sub) {
    throw new Error(`"${dir.name}" is not an atrain archive (no atrain/ directory)`);
  }
  const index = await sub.getFileHandle('atrain.index.jsonl').catch((err) => {
    if (missing(err)) return null;
    throw err;
  });
  if (!index) {
    throw new Error(`"${dir.name}" is not an atrain archive (missing atrain/atrain.index.jsonl)`);
  }
}

/**
 * Resolve a repo-relative path, throwing anything that is not a plain
 * "missing entry" (a revoked permission or a moved folder must surface, not
 * look like an absent file).
 */
async function resolveFile(
  dir: FileSystemDirectoryHandle,
  rel: string,
): Promise<FileSystemFileHandle | null> {
  const segments = rel.split('/').filter(Boolean);
  const name = segments.pop();
  if (!name) return null;
  const missing = (err: unknown) =>
    err instanceof DOMException && err.name === 'NotFoundError';
  let current = dir;
  for (const segment of segments) {
    const next = await current.getDirectoryHandle(segment).catch((err) => {
      if (missing(err)) return null;
      throw err;
    });
    if (!next) return null;
    current = next;
  }
  return current.getFileHandle(name).catch((err) => {
    if (missing(err)) return null;
    throw err;
  });
}

/** Read a repo-relative text file; null when absent. */
export async function readArchiveText(
  dir: FileSystemDirectoryHandle,
  rel: string,
  signal?: AbortSignal,
): Promise<string | null> {
  if (signal?.aborted) throw new DOMException('aborted', 'AbortError');
  const fh = await resolveFile(dir, rel);
  if (!fh) return null;
  const file = await fh.getFile();
  if (signal?.aborted) throw new DOMException('aborted', 'AbortError');
  return file.text();
}

/** Read a repo-relative file's bytes; null when absent. */
export async function readArchiveBytes(
  dir: FileSystemDirectoryHandle,
  rel: string,
  signal?: AbortSignal,
): Promise<Uint8Array | null> {
  if (signal?.aborted) throw new DOMException('aborted', 'AbortError');
  const fh = await resolveFile(dir, rel);
  if (!fh) return null;
  const file = await fh.getFile();
  if (signal?.aborted) throw new DOMException('aborted', 'AbortError');
  return new Uint8Array(await file.arrayBuffer());
}

/**
 * Branch name from `.git/HEAD` (`ref: refs/heads/<name>`), or null when the
 * folder has no git metadata or HEAD is detached. Display-only.
 */
export async function readFolderBranch(dir: FileSystemDirectoryHandle): Promise<string | null> {
  const text = await readArchiveText(dir, '.git/HEAD');
  if (!text) return null;
  const match = text.trim().match(/^ref: refs\/heads\/(.+)$/);
  return match ? match[1] : null;
}

/**
 * Throw when bytes are a Git LFS pointer instead of real content: a local
 * checkout without `git lfs pull` keeps pointers in the working tree, and
 * projecting one would corrupt the query DB with a hash mismatch at best.
 */
export function assertNotLfsPointer(bytes: Uint8Array, path: string): void {
  if (bytes.byteLength === 0 || bytes.byteLength > 1024) return;
  const text = new TextDecoder().decode(bytes);
  if (!text.startsWith(LFS_POINTER_PREFIX)) return;
  const pointer = parseLfsPointer(text);
  throw new Error(
    `"${path}" is a Git LFS pointer, not content. Run "git lfs pull" in the folder ` +
      `(oid ${pointer?.oid ?? 'unknown'}) and resync.`,
  );
}

/** Catalogs read from a local folder; mirrors hosts/github.ts fetchCatalogs. */
export async function fetchLocalCatalogs(
  ref: RepoRef,
  dir: FileSystemDirectoryHandle,
  signal?: AbortSignal,
): Promise<ArchiveCatalogs> {
  const [indexText, sessionsText, toml, annotations] = await Promise.all([
    readArchiveText(dir, 'atrain/atrain.index.jsonl', signal),
    readArchiveText(dir, 'atrain/atrain.sessions.jsonl', signal),
    readArchiveText(dir, 'atrain/atrain.toml', signal).catch(() => null),
    readArchiveText(dir, 'atrain/annotations.jsonl', signal).catch(() => null),
  ]);
  if (indexText === null) {
    throw new Error(`no atrain archive found in "${dir.name}" (missing atrain/atrain.index.jsonl)`);
  }
  return {
    ref,
    index: dedupeShardIndex(parseJsonl<ShardIndexEntry>(indexText)),
    sessions: sessionsText
      ? parseJsonl<SessionCatalogEntry>(sessionsText).map(normalizeSessionCatalogEntry)
      : [],
    toml,
    annotations,
  };
}

/** Media index from a local folder; null when the archive has no media. */
export async function fetchLocalMediaIndex(
  dir: FileSystemDirectoryHandle,
  signal?: AbortSignal,
): Promise<MediaIndexEntry[] | null> {
  const text = await readArchiveText(dir, MEDIA_INDEX_PATH, signal);
  return text === null ? null : parseJsonl<MediaIndexEntry>(text);
}