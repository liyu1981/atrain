// Per-repo OPFS layout:
//   atrain-web/repos/<slug>/
//     meta.json, atrain.toml, catalogs/*.jsonl, shards/<shard_id>.zst,
//     media/<id>, query.db (disposable projection; rebuildable from shards)
import {
  dirBytes,
  getDir,
  getWebRoot,
  readBytes,
  readDir,
  readText,
  removeEntry,
  writeBytes,
  writeText,
} from './opfs';
import type { RepoRef } from '~/hosts/types';

export interface RepoMeta {
  /** Forge hostname; absent only in legacy caches, which are purged on load. */
  host: string;
  owner: string;
  repo: string;
  /** Git ref used for raw fetches; 'HEAD' resolves the default branch. */
  ref: string;
  /**
   * Human-readable origin when the load named a branch, e.g.
   * `github.com/liyu1981/suwu@branch_a` (doc/web-viewer-branch-plan).
   * Display-only; Update uses it to follow that branch's head.
   */
  source?: string;
  addedAt: number;
  lastSyncAt?: number;
  /**
   * Local-folder caches only (host `folder`): the folder's leaf name and the
   * branch read from `.git/HEAD` at sync time. Display-only; the identity is
   * the minted uid in `owner`/`repo` (doc/local-repo-plan.md L2).
   */
  folderName?: string;
  folderBranch?: string;
  /** Archive schema_version from atrain.toml / query_meta when known. */
  archiveSchemaVersion?: number;
  /** Last synced shard catalog (deduped index) snapshot. */
  catalog?: unknown;
}

export function repoSlug(ref: RepoRef): string {
  const safe = (s: string) => s.replace(/[^A-Za-z0-9._-]+/g, '_');
  return `${safe(ref.host)}__${safe(ref.owner)}__${safe(ref.repo)}@${safe(ref.ref)}`;
}

const CATALOGS = {
  index: 'index.jsonl',
  sessions: 'sessions.jsonl',
  toml: 'atrain.toml',
  annotations: 'annotations.jsonl',
  media: 'media.index.jsonl',
} as const;

export class RepoStore {
  private constructor(
    readonly slug: string,
    readonly meta: RepoMeta,
    private readonly root: FileSystemDirectoryHandle,
    private readonly catalogsDir: FileSystemDirectoryHandle,
    private readonly shardsDir: FileSystemDirectoryHandle,
    private readonly mediaDir: FileSystemDirectoryHandle,
  ) {}

  static async open(ref: RepoRef, opts: { create?: boolean } = {}): Promise<RepoStore> {
    const webRoot = await getWebRoot(true);
    const repos = await getDir(webRoot, 'repos');
    const slug = repoSlug(ref);
    const root = await getDir(repos, slug);
    const catalogsDir = await getDir(root, 'catalogs');
    const shardsDir = await getDir(root, 'shards');
    const mediaDir = await getDir(root, 'media');
    const existing = await readText(root, 'meta.json');
    const now = Date.now();
    const meta: RepoMeta = existing
      ? (JSON.parse(existing) as RepoMeta)
      : { host: ref.host, owner: ref.owner, repo: ref.repo, ref: ref.ref, addedAt: now };
    if (opts.create !== false) {
      meta.host = ref.host;
      meta.owner = ref.owner;
      meta.repo = ref.repo;
      meta.ref = ref.ref;
      // Remember the branch-initiated source when one is threaded through;
      // never clear an existing label (sha-only opens carry no source).
      if (ref.source) meta.source = ref.source;
      await writeText(root, 'meta.json', JSON.stringify(meta, null, 2));
    }
    return new RepoStore(slug, meta, root, catalogsDir, shardsDir, mediaDir);
  }

  /** List cached repos (those with a meta.json). */
  static async list(): Promise<RepoMeta[]> {
    const webRoot = await getWebRoot(false);
    let repos: FileSystemDirectoryHandle;
    try {
      repos = await webRoot.getDirectoryHandle('repos', { create: false });
    } catch {
      return [];
    }
    const out: RepoMeta[] = [];
    for (const slug of await readDir(repos)) {
      const dir = await repos.getDirectoryHandle(slug, { create: false });
      const raw = await readText(dir, 'meta.json');
      if (!raw) continue;
      try {
        out.push(JSON.parse(raw) as RepoMeta);
      } catch {
        // skip corrupt entry
      }
    }
    out.sort((a, b) => (b.lastSyncAt ?? b.addedAt) - (a.lastSyncAt ?? a.addedAt));
    return out;
  }

  async saveMeta(): Promise<void> {
    await writeText(this.root, 'meta.json', JSON.stringify(this.meta, null, 2));
  }

  async writeCatalog(name: keyof typeof CATALOGS, text: string): Promise<void> {
    await writeText(this.catalogsDir, CATALOGS[name], text);
  }

  async readCatalog(name: keyof typeof CATALOGS): Promise<string | null> {
    return readText(this.catalogsDir, CATALOGS[name]);
  }

  async hasShard(shardId: string): Promise<boolean> {
    return (await readBytes(this.shardsDir, `${shardId}.zst`)) !== null;
  }

  async saveShard(shardId: string, bytes: Uint8Array): Promise<void> {
    await writeBytes(this.shardsDir, `${shardId}.zst`, bytes);
  }

  async loadShard(shardId: string): Promise<Uint8Array | null> {
    return readBytes(this.shardsDir, `${shardId}.zst`);
  }

  async saveMedia(id: string, bytes: Uint8Array): Promise<void> {
    await writeBytes(this.mediaDir, id.replace(/[^A-Za-z0-9._-]/g, '_'), bytes);
  }

  async loadMedia(id: string): Promise<Uint8Array | null> {
    return readBytes(this.mediaDir, id.replace(/[^A-Za-z0-9._-]/g, '_'));
  }

  /** Cached media pack bytes, keyed by the repo-relative pack path. */
  private packFileName(packPath: string): string {
    return packPath.replace(/[^A-Za-z0-9._-]/g, '_');
  }

  async savePack(packPath: string, bytes: Uint8Array): Promise<void> {
    await writeBytes(this.mediaDir, this.packFileName(packPath), bytes);
  }

  async loadPack(packPath: string): Promise<Uint8Array | null> {
    return readBytes(this.mediaDir, this.packFileName(packPath));
  }

  async loadQueryDb(): Promise<Uint8Array | null> {
    return readBytes(this.root, 'query.db');
  }

  async saveQueryDb(bytes: Uint8Array): Promise<void> {
    await writeBytes(this.root, 'query.db', bytes);
  }

  async hasQueryDb(): Promise<boolean> {
    return (await readBytes(this.root, 'query.db')) !== null;
  }

  async removeQueryDb(): Promise<void> {
    await removeEntry(this.root, 'query.db');
  }

  /** Estimated bytes used by this repo's OPFS folder. */
  async sizeBytes(): Promise<number> {
    return dirBytes(this.root);
  }

  /** Delete the whole cached repo (shards, catalogs, query.db). */
  static async delete(ref: RepoRef): Promise<void> {
    const webRoot = await getWebRoot(false);
    const repos = await getDir(webRoot, 'repos');
    await removeEntry(repos, repoSlug(ref));
  }

  /**
   * Delete a pre-host legacy cache directory (`owner__repo@ref` slug). Only
   * used by the home page's legacy purge; new caches are always host-qualified.
   */
  static async deleteLegacy(meta: RepoMeta): Promise<void> {
    const safe = (s: string) => s.replace(/[^A-Za-z0-9._-]+/g, '_');
    const webRoot = await getWebRoot(false);
    const repos = await getDir(webRoot, 'repos');
    await removeEntry(repos, `${safe(meta.owner)}__${safe(meta.repo)}@${safe(meta.ref)}`);
  }
}

/** Single-writer sync lock per repo across tabs, via the Web Locks API. */
export async function withRepoLock<T>(
  slug: string,
  fn: () => Promise<T>,
  opts: { ifAvailable?: boolean } = {},
): Promise<T | null> {
  const locks = (navigator as Navigator & { locks?: LockManager }).locks;
  if (!locks) return fn();
  return locks.request(
    `atrain-web:repo:${slug}`,
    { mode: 'exclusive', ...(opts.ifAvailable ? { ifAvailable: true } : {}) },
    async (lock) => {
      if (opts.ifAvailable && !lock) return null;
      return fn();
    },
  ) as Promise<T | null>;
}
