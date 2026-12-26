// Archive-format helpers shared by every host source (GitHub today, local
// folders next): catalog row types, JSONL parsing, and the shard-index
// dedupe. Forge-specific fetching stays in the adapter modules; nothing here
// may touch the network or the File System Access API.

import type { RepoRef } from './types';
import { normalizeModelFields } from '../utils/model';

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

export interface LfsPointer {
  oid: string;
  size: number;
}

/** Parse a Git LFS pointer file, or return null when bytes are real content. */
export function parseLfsPointer(text: string): LfsPointer | null {
  if (!text.startsWith('version https://git-lfs.github.com/spec/v1')) return null;
  const oid = text.match(/^oid sha256:([0-9a-f]{64})$/m)?.[1];
  const size = text.match(/^size (\d+)$/m)?.[1];
  if (!oid || !size) return null;
  return { oid, size: Number(size) };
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

/** Normalize legacy raw-JSON model fields on a catalog row. */
export function normalizeSessionCatalogEntry(entry: SessionCatalogEntry): SessionCatalogEntry {
  const [model_provider, model_id] = normalizeModelFields(
    entry.model_provider,
    entry.model_id,
  );
  return { ...entry, model_provider, model_id };
}