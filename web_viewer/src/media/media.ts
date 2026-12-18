// On-demand media loading: resolve a blob id through the projected `media`
// table, fetch (and OPFS-cache) its media pack from the forge, then extract
// the blob bytes via atrain-wasm (zstd decompress + offset/length slice +
// blake3 verification against the blob id).
import { initAtrainWasm, read_media_blob } from '~/wasm/atrain';
import type { MemoryDatabase } from '~/db/sqlite';
import { getMediaEntry } from '~/db/queries';
import type { RepoStore } from '~/storage/repoStore';
import { fetchLfsOrRawFile, type RepoRef } from '~/hosts';

/** Where a media load currently is; drives the lightbox status line. */
export interface MediaProgress {
  phase: 'download' | 'extract';
  /** Repo-relative pack path (download phase). */
  pack?: string;
  /** Bytes received so far (download phase). */
  received?: number;
  /** Expected pack bytes, or null when the size is unknown. */
  total?: number | null;
}

export interface LoadMediaOptions {
  signal?: AbortSignal;
  onProgress?: (p: MediaProgress) => void;
}

/** The archive cannot serve this blob (no index entry, or pack unavailable). */
export class MediaUnavailableError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'MediaUnavailableError';
  }
}

export interface MediaBlob {
  bytes: Uint8Array;
  /** From the media index, e.g. `image/png`. */
  mediaType: string;
}

/**
 * In-flight pack downloads keyed by repo-relative pack path, so several image
 * clicks on blobs from the same pack share one fetch.
 */
const inflightPacks = new Map<string, Promise<Uint8Array>>();

async function downloadPack(
  store: RepoStore,
  ref: RepoRef,
  packPath: string,
  opts: LoadMediaOptions,
): Promise<Uint8Array> {
  let pending = inflightPacks.get(packPath);
  if (!pending) {
    pending = (async () => {
      const bytes = await fetchLfsOrRawFile(ref, packPath, opts.signal, (received, total) => {
        opts.onProgress?.({ phase: 'download', pack: packPath, received, total });
      });
      await store.savePack(packPath, bytes);
      return bytes;
    })();
    pending = pending.finally(() => inflightPacks.delete(packPath));
    inflightPacks.set(packPath, pending);
  }
  return pending;
}

/**
 * Load one media blob by id. Throws `MediaUnavailableError` when the archive
 * has no index entry for the id; other errors (network, LFS, corrupt pack)
 * propagate as-is for the caller to display.
 */
export async function loadMediaBlob(
  db: MemoryDatabase,
  store: RepoStore,
  ref: RepoRef,
  id: string,
  opts: LoadMediaOptions = {},
): Promise<MediaBlob> {
  const entry = await getMediaEntry(db, id);
  if (!entry) {
    throw new MediaUnavailableError(
      `No media index entry for ${id.slice(0, 12)}… — this archive stores no media ` +
        'bytes for that blob (archived with [media].store_images = "none", or the ' +
        'source never emitted it).',
    );
  }
  let pack = await store.loadPack(entry.pack);
  if (!pack) {
    pack = await downloadPack(store, ref, entry.pack, opts);
  }
  opts.onProgress?.({ phase: 'extract', pack: entry.pack });
  await initAtrainWasm();
  // read_media_blob verifies the extracted bytes hash to `id` (blake3).
  const bytes = read_media_blob(pack, BigInt(entry.offset), BigInt(entry.length), id);
  return { bytes, mediaType: entry.media_type };
}
