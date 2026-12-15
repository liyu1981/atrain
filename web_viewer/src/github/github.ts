// Public-GitHub archive fetching using raw.githubusercontent.com +
// media.githubusercontent.com (both CORS-open; verified in plan §5).
// No auth: 'HEAD' resolves the default branch. The only GitHub API call is
// fetchLatestCommitSha (unauthenticated, public repos), used by the home
// page's Update button.
export interface RepoRef {
  owner: string;
  repo: string;
  ref: string;
}

const OWNER_RE = /^[A-Za-z0-9_.-]+$/;
const REPO_RE = /^[A-Za-z0-9_.-]+$/;

/** Parse a GitHub repo reference: URL, `owner/repo`, optionally with ref. */
export function parseRepoInput(input: string): RepoRef | null {
  const raw = input.trim();
  if (!raw) return null;
  let owner = '';
  let repo = '';
  let ref = 'HEAD';

  // git@github.com:owner/repo.git
  const ssh = raw.match(/^git@github\.com:([^/]+)\/([^/]+?)(?:\.git)?$/);
  if (ssh) {
    owner = ssh[1];
    repo = ssh[2];
  } else {
    let rest = raw;
    const url = raw.match(/^(?:https?:\/\/)?(?:www\.)?github\.com\/(.+)$/i);
    if (url) rest = url[1];
    rest = rest.replace(/\.git$/, '').replace(/^\/+|\/+$/g, '');
    const segments = rest.split('/').filter(Boolean);
    if (segments.length < 2) return null;
    owner = segments[0];
    repo = segments[1];
    // github.com/o/r/tree/<ref>
    if (segments[2] === 'tree' && segments[3]) ref = segments.slice(3).join('/');
  }
  if (!OWNER_RE.test(owner) || !REPO_RE.test(repo)) return null;
  return { owner, repo, ref: ref || 'HEAD' };
}

export function rawUrl(r: RepoRef, path: string): string {
  const p = path.replace(/^\/+/, '');
  return `https://raw.githubusercontent.com/${encodeURIComponent(r.owner)}/${encodeURIComponent(
    r.repo,
  )}/${encodeURIComponent(r.ref)}/${p}`;
}

export function mediaUrl(r: RepoRef, path: string): string {
  const p = path.replace(/^\/+/, '');
  return `https://media.githubusercontent.com/media/${encodeURIComponent(
    r.owner,
  )}/${encodeURIComponent(r.repo)}/${encodeURIComponent(r.ref)}/${p}`;
}

/** Latest commit sha on the default branch (unauthenticated public API). */
export async function fetchLatestCommitSha(
  owner: string,
  repo: string,
  signal?: AbortSignal,
): Promise<string> {
  const url = `https://api.github.com/repos/${encodeURIComponent(owner)}/${encodeURIComponent(
    repo,
  )}/commits?per_page=1`;
  const res = await fetch(url, { signal, headers: { Accept: 'application/vnd.github+json' } });
  if (!res.ok) {
    throw new Error(`fetch latest commit for ${owner}/${repo}: HTTP ${res.status}`);
  }
  const data = (await res.json()) as unknown;
  const first = Array.isArray(data) ? data[0] : null;
  const sha =
    first && typeof first === 'object' && 'sha' in first
      ? String((first as { sha?: unknown }).sha)
      : null;
  if (!sha) throw new Error(`fetch latest commit for ${owner}/${repo}: empty response`);
  return sha;
}

export class NotFoundError extends Error {
  constructor(url: string) {
    super(`not found: ${url}`);
    this.name = 'NotFoundError';
  }
}

export async function fetchRawText(
  r: RepoRef,
  path: string,
  signal?: AbortSignal,
): Promise<string | null> {
  const url = rawUrl(r, path);
  const res = await fetch(url, { signal });
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(`fetch ${url}: HTTP ${res.status}`);
  return res.text();
}

export interface LfsPointer {
  oid: string;
  size: number;
}

/** Reports bytes received for a download; `total` is null when unknown. */
export type ByteProgress = (received: number, total: number | null) => void;

/** Read a response body, reporting progress per chunk when a callback is given. */
async function readWithProgress(res: Response, onProgress?: ByteProgress): Promise<Uint8Array> {
  const lengthHeader = res.headers.get('content-length');
  const total = lengthHeader !== null ? Number(lengthHeader) : null;
  if (!res.body || !onProgress) {
    const bytes = new Uint8Array(await res.arrayBuffer());
    onProgress?.(bytes.byteLength, Number.isFinite(total ?? NaN) ? total : null);
    return bytes;
  }
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let received = 0;
  onProgress(0, Number.isFinite(total ?? NaN) ? total : null);
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (value) {
      chunks.push(value);
      received += value.byteLength;
      onProgress(received, Number.isFinite(total ?? NaN) ? total : null);
    }
  }
  const out = new Uint8Array(received);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return out;
}

/** Parse a Git LFS pointer file, or return null when bytes are real content. */
export function parseLfsPointer(text: string): LfsPointer | null {
  if (!text.startsWith('version https://git-lfs.github.com/spec/v1')) return null;
  const oid = text.match(/^oid sha256:([0-9a-f]{64})$/m)?.[1];
  const size = text.match(/^size (\d+)$/m)?.[1];
  if (!oid || !size) return null;
  return { oid, size: Number(size) };
}

/**
 * Fetch a shard's real compressed bytes. `raw.githubusercontent.com` serves
 * LFS pointer files for LFS-backed repos; in that case resolve the blob from
 * `media.githubusercontent.com/media/...` (CORS `*`, supports Range).
 */
export async function fetchLfsOrRawFile(
  r: RepoRef,
  path: string,
  signal?: AbortSignal,
  onProgress?: ByteProgress,
): Promise<Uint8Array> {
  const rawRes = await fetch(rawUrl(r, path), { signal });
  if (rawRes.status === 404) throw new NotFoundError(rawUrl(r, path));
  if (!rawRes.ok) throw new Error(`fetch ${rawUrl(r, path)}: HTTP ${rawRes.status}`);
  const rawBytes = await readWithProgress(rawRes, onProgress);

  // LFS pointer files are small text; only decode when that is plausible.
  if (rawBytes.byteLength < 1024) {
    const text = new TextDecoder().decode(rawBytes);
    const pointer = parseLfsPointer(text);
    if (pointer) {
      const mediaRes = await fetch(mediaUrl(r, path), { signal });
      if (!mediaRes.ok) {
        throw new Error(
          `LFS object fetch failed for ${path}: HTTP ${mediaRes.status} (${mediaUrl(r, path)})`,
        );
      }
      // The pointer bytes were only a probe; report against the real object.
      const bytes = await readWithProgress(mediaRes, onProgress);
      if (bytes.byteLength !== pointer.size) {
        throw new Error(
          `LFS object size mismatch for ${path}: expected ${pointer.size}, got ${bytes.byteLength}`,
        );
      }
      return bytes;
    }
  }
  return rawBytes;
}

export interface ShardIndexEntry {
  shard_id: string;
  path: string;
  record_codec: string;
  compression: string;
  dict_version?: string | null;
  tool_version: string;
  created_at: number;
  source_kinds: string[];
  logical_sha256: string;
  file_sha256: string;
  bytes: number;
  uncompressed_bytes: number;
  record_count: number;
  session_count: number;
  session_first_started_at: number;
  session_last_started_at: number;
}

export interface SessionCatalogEntry {
  session_id: string;
  shard: string;
  shard_id: string;
  source_kind: string;
  project_id?: string | null;
  title?: string | null;
  started_at: number;
  ended_at?: number | null;
  model_provider?: string | null;
  model_id?: string | null;
  record_count: number;
  message_count: number;
  session_hash: string;
}

export function parseJsonl<T>(text: string): T[] {
  const out: T[] = [];
  for (const line of text.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    out.push(JSON.parse(trimmed) as T);
  }
  return out;
}

/** Later lines win on duplicate shard ids; sorted by shard_id (dedupe_index). */
export function dedupeShardIndex(entries: ShardIndexEntry[]): ShardIndexEntry[] {
  const byId = new Map<string, ShardIndexEntry>();
  for (const e of entries) byId.set(e.shard_id, e);
  return [...byId.values()].sort((a, b) => a.shard_id.localeCompare(b.shard_id));
}

export interface ArchiveCatalogs {
  ref: RepoRef;
  index: ShardIndexEntry[];
  sessions: SessionCatalogEntry[];
  toml: string | null;
  annotations: string | null;
}

export async function fetchCatalogs(
  ref: RepoRef,
  signal?: AbortSignal,
): Promise<ArchiveCatalogs> {
  const [indexText, sessionsText, toml, annotations] = await Promise.all([
    fetchRawText(ref, 'atrain/atrain.index.jsonl', signal),
    fetchRawText(ref, 'atrain/atrain.sessions.jsonl', signal),
    fetchRawText(ref, 'atrain/atrain.toml', signal).catch(() => null),
    fetchRawText(ref, 'atrain/annotations.jsonl', signal).catch(() => null),
  ]);
  if (indexText === null) {
    throw new Error(
      `no atrain archive found in ${ref.owner}/${ref.repo}@${ref.ref} (missing atrain/atrain.index.jsonl)`,
    );
  }
  return {
    ref,
    index: dedupeShardIndex(parseJsonl<ShardIndexEntry>(indexText)),
    sessions: sessionsText ? parseJsonl<SessionCatalogEntry>(sessionsText) : [],
    toml,
    annotations,
  };
}
