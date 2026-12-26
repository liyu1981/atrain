// Forge registry + forge-agnostic repo-reference parsing
// (doc/repo-host-scheme-plan.md R1/R3). Canonical URL form:
// `repo=<host>/<owner>/<repo>`; legacy two-segment `owner/repo` links parse
// against the default host and are canonicalized by the router on load.
import { githubAdapter } from './github';
import { FOLDER_HOST, folderRepoRef } from './local';
import type { HostAdapter, RepoRef } from './types';

export { DEFAULT_HOST } from './types';
export type { HostAdapter, RepoRef } from './types';
export { isSha, NotFoundError } from './github';
export { fetchCatalogs, fetchMediaIndex, fetchRawText, fetchLfsOrRawFile } from './github';
export {
  dedupeShardIndex,
  normalizeSessionCatalogEntry,
  parseJsonl,
  parseLfsPointer,
  MEDIA_INDEX_PATH,
  type ArchiveCatalogs,
  type LfsPointer,
  type MediaIndexEntry,
  type ShardIndexEntry,
  type SessionCatalogEntry,
} from './common';
export {
  FOLDER_HOST,
  folderRepoRef,
  isFolderRef,
  validateArchive,
} from './local';

const ADAPTERS: HostAdapter[] = [githubAdapter];

/** Adapter for a hostname, or null when this build does not know the forge. */
export function adapterFor(host: string): HostAdapter | null {
  return ADAPTERS.find((a) => a.host === host) ?? null;
}

/**
 * Parse user input into a host-qualified ref. Accepts, in order: ssh URLs
 * (`git@host:owner/repo.git`), scheme/www URLs on any known host, host-
 * qualified paths (`github.com/owner/repo`, `host/owner/repo` with >=3
 * segments and a dotted first segment), and legacy bare `owner/repo`
 * (default host). A trailing `@<name>` suffix pins a branch/tag (slashes
 * allowed) or a bare sha — `owner/repo@branch_a`, `host/owner/repo@v1.2`.
 * Unknown hosts yield null, never a silent guess.
 */
export function parseRepoInput(input: string): RepoRef | null {
  const raw = input.trim();
  if (!raw) return null;

  // Local folder ref: `folder/<uid>` (doc/local-repo-plan.md). The minted uid
  // is the folder's only stable identity in the browser; the display name
  // lives in the handle registry and the cache meta.
  const folder = raw.match(/^folder\/([A-Za-z0-9_-]+)$/i);
  if (folder) return folderRepoRef(folder[1].toLowerCase());

  let host: string;
  let path: string;
  const ssh = raw.match(/^git@([^:/]+):(.+?)(?:\.git)?$/);
  if (ssh) {
    host = ssh[1];
    path = ssh[2];
  } else {
    const schemeed = /^(https?:\/\/|www\.)/i.test(raw);
    const firstSegment = raw.split('/')[0] ?? '';
    const hostQualified = schemeed || (raw.split('/').length >= 3 && firstSegment.includes('.'));
    if (hostQualified) {
      const url = raw.match(/^(?:https?:\/\/)?(?:www\.)?([^/]+)\/(.+)$/i);
      if (!url) return null;
      host = url[1];
      path = url[2];
    } else {
      host = 'github.com';
      path = raw;
    }
  }
  host = host.toLowerCase();
  path = path.replace(/\.git$/, '').replace(/^\/+|\/+$/g, '');
  // `owner/repo@branch` sugar: everything after the first '@' is the branch
  // (slashes allowed, e.g. `feature/x`). The ssh form was matched above, so
  // an '@' here is always the branch suffix.
  let branch: string | null = null;
  const at = path.indexOf('@');
  if (at !== -1) {
    branch = path.slice(at + 1);
    path = path.slice(0, at);
    if (!branch) return null;
  }
  const segments = path.split('/').filter(Boolean);
  if (segments.length < 2) return null;
  const adapter = adapterFor(host);
  if (!adapter) return null;
  const parsed = adapter.parseSegments(segments);
  if (!parsed) return null;
  return { host, ...parsed, ref: branch ?? parsed.ref };
}

/** Canonical `repo` query-param form: always host-qualified. */
export function canonicalRepoParam(ref: RepoRef): string {
  // Folder refs carry the uid twice (owner and repo); the canonical form is
  // the short `folder/<uid>`.
  if (ref.host === FOLDER_HOST) return `${FOLDER_HOST}/${ref.repo}`;
  return `${ref.host}/${ref.owner}/${ref.repo}`;
}

/** Raw file URL for a ref on its forge. */
export function rawUrl(r: RepoRef, path: string): string {
  const adapter = adapterFor(r.host);
  if (!adapter) throw new Error(`unknown forge host: ${r.host}`);
  return adapter.rawUrl(r, path);
}

/** LFS blob URL for a ref on its forge. */
export function mediaUrl(r: RepoRef, path: string): string {
  const adapter = adapterFor(r.host);
  if (!adapter) throw new Error(`unknown forge host: ${r.host}`);
  return adapter.mediaUrl(r, path);
}

/**
 * Concrete commit sha for a ref on its forge. `r.ref` may be a branch/tag
 * name (resolved via the API, 404 → NotFoundError), a bare sha (returned
 * as-is), or absent/'HEAD' (default-branch head).
 */
export async function resolveSha(
  r: Pick<RepoRef, 'host' | 'owner' | 'repo'> & { ref?: string },
  signal?: AbortSignal,
): Promise<string> {
  const adapter = adapterFor(r.host);
  if (!adapter) throw new Error(`unknown forge host: ${r.host}`);
  return adapter.resolveSha(r.owner, r.repo, r.ref, signal);
}