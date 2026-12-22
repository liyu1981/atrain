// GitHub host adapter (doc/repo-host-scheme-plan.md R2). Public reads use
// raw/media.githubusercontent.com (CORS-open) plus unauthenticated
// api.github.com sha resolution. Private repos are intentionally NOT
// supported in this static viewer; doc/web-viewer-private-repo-plan.md
// records the CORS findings and why a hosted app or thin proxy would be
// necessary.
import type { HostAdapter, RepoRef } from './types';
import { normalizeModelFields } from '../utils/model';

const API_BASE = 'https://api.github.com';

const OWNER_RE = /^[A-Za-z0-9_.-]+$/;
const REPO_RE = /^[A-Za-z0-9_.-]+$/;

/** GitHub path segments: `owner/repo` with optional `tree/<ref>` suffix. */
function parseSegments(
  segments: string[],
): { owner: string; repo: string; ref: string } | null {
  if (segments.length < 2) return null;
  const owner = segments[0];
  const repo = segments[1];
  // github.com/o/r/tree/<ref>
  let ref = 'HEAD';
  if (segments[2] === 'tree' && segments[3]) ref = segments.slice(3).join('/');
  if (!OWNER_RE.test(owner) || !REPO_RE.test(repo)) return null;
  return { owner, repo, ref: ref || 'HEAD' };
}

/**
 * Encode a git ref for URL path use. Branch names may contain slashes
 * (`feature/x`); raw/media.githubusercontent.com need those as literal `/`,
 * so encode each segment separately instead of `%2F`-ing the whole ref.
 */
function encodeRef(ref: string): string {
  return ref.split('/').map(encodeURIComponent).join('/');
}

function rawUrl(r: RepoRef, path: string): string {
  const p = path.replace(/^\/+/, '');
  return `https://raw.githubusercontent.com/${encodeURIComponent(r.owner)}/${encodeURIComponent(
    r.repo,
  )}/${encodeRef(r.ref)}/${p}`;
}

function mediaUrl(r: RepoRef, path: string): string {
  const p = path.replace(/^\/+/, '');
  return `https://media.githubusercontent.com/media/${encodeURIComponent(
    r.owner,
  )}/${encodeURIComponent(r.repo)}/${encodeRef(r.ref)}/${p}`;
}

/** A bare (abbreviated or full) git commit sha, hex only. */
export function isSha(ref: string): boolean {
  return /^[0-9a-f]{6,40}$/i.test(ref);
}

/**
 * Concrete commit sha for a ref (unauthenticated public API):
 * - absent or 'HEAD' → latest commit on the default branch;
 * - bare sha → passed through (no API call);
 * - branch/tag name → `GET /commits/<ref>`; a 404 throws NotFoundError so
 *   callers can tell "invalid branch" apart from transport failures.
 */
async function resolveSha(
  owner: string,
  repo: string,
  ref?: string,
  signal?: AbortSignal,
): Promise<string> {
  if (ref && ref !== 'HEAD' && isSha(ref)) return ref;
  const base = `https://api.github.com/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}`;
  const url = ref && ref !== 'HEAD' ? `${base}/commits/${encodeRef(ref)}` : `${base}/commits?per_page=1`;
  const res = await fetch(url, {
    signal,
    headers: { Accept: 'application/vnd.github+json' },
  });
  if (res.status === 404 && ref && ref !== 'HEAD') {
    throw new NotFoundError(`ref ${ref} of ${owner}/${repo}`);
  }
  if (!res.ok) {
    throw new Error(`fetch latest commit for ${owner}/${repo}: HTTP ${res.status}`);
  }
  const data = (await res.json()) as unknown;
  if (ref && ref !== 'HEAD') {
    const sha =
      data && typeof data === 'object' && 'sha' in data
        ? String((data as { sha?: unknown }).sha)
        : null;
    if (!sha) throw new Error(`fetch commit ${ref} for ${owner}/${repo}: empty response`);
    return sha;
  }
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

/** Repo-relative path of the media blob index (default `media_dir`). */
export const MEDIA_INDEX_PATH = 'atrain/media/media.index.jsonl';

/** One line of `media.index.jsonl`: where a blob lives inside a media pack. */
export interface MediaIndexEntry {
  /** blake3(content), hex. */
  id: string;
  /** e.g. `image/png`. */
  media_type: string;
  /** Uncompressed blob size in bytes. */
  raw_size: number;
  /** Pack path relative to the repo root, e.g. `atrain/media/pack-0001.pack.zst`. */
  pack: string;
  /** Byte offset within the **decompressed** pack stream. */
  offset: number;
  /** Blob length in bytes. */
  length: number;
}

/**
 * Fetch the media blob index. Returns `null` when the archive has no media
 * (404 — e.g. archived with `[media].store_images = "none"`), so callers can
 * tell "no media" apart from a transport error.
 */
export async function fetchMediaIndex(
  ref: RepoRef,
  signal?: AbortSignal,
): Promise<MediaIndexEntry[] | null> {
  const text = await fetchRawText(ref, MEDIA_INDEX_PATH, signal);
  return text === null ? null : parseJsonl<MediaIndexEntry>(text);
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
      `no atrain archive found in ${ref.host}/${ref.owner}/${ref.repo}@${ref.ref} (missing atrain/atrain.index.jsonl)`,
    );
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

/** Normalize legacy raw-JSON model fields on a catalog row. */
export function normalizeSessionCatalogEntry(entry: SessionCatalogEntry): SessionCatalogEntry {
  const [model_provider, model_id] = normalizeModelFields(
    entry.model_provider,
    entry.model_id,
  );
  return { ...entry, model_provider, model_id };
}

export const githubAdapter: HostAdapter = {
  host: 'github.com',
  parseSegments,
  resolveSha,
  rawUrl,
  mediaUrl,
};
