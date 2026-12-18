// Forge registry + forge-agnostic repo-reference parsing
// (doc/repo-host-scheme-plan.md R1/R3). Canonical URL form:
// `repo=<host>/<owner>/<repo>`; legacy two-segment `owner/repo` links parse
// against the default host and are canonicalized by the router on load.
import { githubAdapter } from './github';
import type { HostAdapter, RepoRef } from './types';

export { DEFAULT_HOST } from './types';
export type { HostAdapter, RepoRef } from './types';
export {
  dedupeShardIndex,
  fetchCatalogs,
  fetchMediaIndex,
  fetchRawText,
  fetchLfsOrRawFile,
  parseJsonl,
  parseLfsPointer,
  MEDIA_INDEX_PATH,
  type ArchiveCatalogs,
  type LfsPointer,
  type MediaIndexEntry,
  type ShardIndexEntry,
  type SessionCatalogEntry,
} from './github';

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
 * (default host). Unknown hosts yield null, never a silent guess.
 */
export function parseRepoInput(input: string): RepoRef | null {
  const raw = input.trim();
  if (!raw) return null;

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
  const segments = path.split('/').filter(Boolean);
  if (segments.length < 2) return null;
  const adapter = adapterFor(host);
  if (!adapter) return null;
  const parsed = adapter.parseSegments(segments);
  if (!parsed) return null;
  return { host, ...parsed };
}

/** Canonical `repo` query-param form: always host-qualified. */
export function canonicalRepoParam(ref: RepoRef): string {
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

/** Concrete commit sha for a ref on its forge. */
export async function resolveSha(
  r: Pick<RepoRef, 'host' | 'owner' | 'repo'>,
  signal?: AbortSignal,
): Promise<string> {
  const adapter = adapterFor(r.host);
  if (!adapter) throw new Error(`unknown forge host: ${r.host}`);
  return adapter.resolveSha(r.owner, r.repo, signal);
}