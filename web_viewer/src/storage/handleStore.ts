// Registry of local folder handles (doc/local-repo-plan.md L2).
//
// `FileSystemDirectoryHandle`s are structured-cloneable, so the handles the
// user picks live in IndexedDB across browser restarts while the archive
// bytes stay in OPFS. Each stored folder gets a minted uid — the real
// identity — so two folders with the same leaf name never collide; the leaf
// name is display-only. Re-picking a folder that is already registered
// reuses its uid via `isSameEntry`.
//
// The registry outlives cache eviction on purpose: deleting an archive keeps
// the handle, so "Re-open" can re-sync without another picker round-trip.

export interface FolderHandleRecord {
  /** Minted identity; doubles as `RepoRef.owner`/`RepoRef.repo` for folder refs. */
  uid: string;
  /** Folder leaf name at pick/sync time (display-only). */
  name: string;
  handle: FileSystemDirectoryHandle;
  addedAt: number;
}

const DB_NAME = 'atrain-local-folders';
const DB_VERSION = 1;
const STORE = 'handles';

let dbPromise: Promise<IDBDatabase> | null = null;

function openDb(): Promise<IDBDatabase> {
  dbPromise ??= new Promise((resolve, reject) => {
    const rq = indexedDB.open(DB_NAME, DB_VERSION);
    rq.onupgradeneeded = () => {
      const db = rq.result;
      if (!db.objectStoreNames.contains(STORE)) {
        const store = db.createObjectStore(STORE, { keyPath: 'uid' });
        store.createIndex('name', 'name');
      }
    };
    rq.onsuccess = () => resolve(rq.result);
    rq.onerror = () => reject(rq.error);
  });
  return dbPromise;
}

function done<T>(rq: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    rq.onsuccess = () => resolve(rq.result);
    rq.onerror = () => reject(rq.error);
  });
}

/** Random 8-hex uid; collision-checked against the registry by the caller's mint path. */
export function mintFolderUid(): string {
  const bytes = new Uint8Array(4);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

export async function listFolderRecords(): Promise<FolderHandleRecord[]> {
  const db = await openDb();
  const tx = db.transaction(STORE, 'readonly');
  const all = await done(tx.objectStore(STORE).getAll());
  return all as FolderHandleRecord[];
}

export async function getFolderRecord(uid: string): Promise<FolderHandleRecord | null> {
  const db = await openDb();
  const tx = db.transaction(STORE, 'readonly');
  const rec = await done(tx.objectStore(STORE).get(uid));
  return (rec as FolderHandleRecord) ?? null;
}

export async function saveFolderRecord(rec: FolderHandleRecord): Promise<void> {
  const db = await openDb();
  const tx = db.transaction(STORE, 'readwrite');
  await done(tx.objectStore(STORE).put(rec));
}

export async function deleteFolderRecord(uid: string): Promise<void> {
  const db = await openDb();
  const tx = db.transaction(STORE, 'readwrite');
  await done(tx.objectStore(STORE).delete(uid));
}

/**
 * The permission API of the File System Access spec (Chrome ships it; the
 * TS DOM lib does not type it yet).
 */
type PermissionAwareHandle = FileSystemDirectoryHandle & {
  queryPermission?(desc: { mode: string }): Promise<string>;
  requestPermission?(desc: { mode: string }): Promise<string>;
};

/**
 * True when `handle` can be read right now. queryPermission is silent; if the
 * grant is missing, requestPermission shows the browser's prompt and needs a
 * user gesture — call this from a click handler.
 */
export async function ensureFolderPermission(
  handle: FileSystemDirectoryHandle,
): Promise<boolean> {
  try {
    const h = handle as PermissionAwareHandle;
    if (typeof h.queryPermission === 'function') {
      if ((await h.queryPermission({ mode: 'read' })) === 'granted') return true;
    }
    if (typeof h.requestPermission !== 'function') return true;
    return (await h.requestPermission({ mode: 'read' })) === 'granted';
  } catch {
    return false;
  }
}

/**
 * The record whose handle is the same folder as `fresh` (platform
 * `isSameEntry`), or null to mint a new uid. Falls back to the fresh handle's
 * comparator when the stored clone lost its methods (test doubles), and to
 * leaf-name equality when neither is available — the last resort only ever
 * matches same-name folders, which the uid scheme already keeps safe.
 */
export async function findRecordForHandle(
  fresh: FileSystemDirectoryHandle,
): Promise<FolderHandleRecord | null> {
  const records = await listFolderRecords();
  for (const rec of records) {
    const stored = rec.handle;
    if (!stored) continue;
    if (typeof stored.isSameEntry === 'function') {
      try {
        if (await stored.isSameEntry(fresh)) return rec;
      } catch {
        // Stored handle unusable (spec change, corrupted record): skip.
      }
    } else if (typeof fresh.isSameEntry === 'function') {
      try {
        if (await fresh.isSameEntry(stored as FileSystemDirectoryHandle)) return rec;
      } catch {
        // Skip; keep scanning.
      }
    } else if (stored.kind === fresh.kind && stored.name === fresh.name) {
      return rec;
    }
  }
  return null;
}