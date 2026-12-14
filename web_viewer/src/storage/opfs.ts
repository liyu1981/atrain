// Small async-OPFS helpers (no COOP/COEP, no sync access handles, works in a
// window on GitHub Pages). All paths are relative to the `atrain-web/` root.
const ROOT_DIR = 'atrain-web';

export class OpfsUnavailableError extends Error {
  constructor() {
    super(
      'OPFS is not available in this browser context. The Origin Private File System ' +
        '(navigator.storage.getDirectory) is only exposed in secure contexts: use ' +
        'https:// or http://localhost (a LAN IP over http is not a secure context).',
    );
    this.name = 'OpfsUnavailableError';
  }
}

/** True when the browser exposes OPFS (secure context: https or localhost). */
export function isOpfsAvailable(): boolean {
  return (
    typeof navigator !== 'undefined' &&
    typeof navigator.storage !== 'undefined' &&
    typeof navigator.storage.getDirectory === 'function'
  );
}

function requireOpfs(): void {
  if (!isOpfsAvailable()) throw new OpfsUnavailableError();
}

export async function getWebRoot(create = true): Promise<FileSystemDirectoryHandle> {
  requireOpfs();
  const origin = await navigator.storage.getDirectory();
  return origin.getDirectoryHandle(ROOT_DIR, { create });
}

export async function getDir(
  parent: FileSystemDirectoryHandle,
  ...parts: string[]
): Promise<FileSystemDirectoryHandle> {
  let dir = parent;
  for (const part of parts) {
    dir = await dir.getDirectoryHandle(part, { create: true });
  }
  return dir;
}

export async function readDir(parent: FileSystemDirectoryHandle): Promise<string[]> {
  const names: string[] = [];
  for await (const [name] of parent.entries()) names.push(name);
  return names.sort();
}

export async function hasEntry(
  parent: FileSystemDirectoryHandle,
  name: string,
  kind: 'file' | 'directory' = 'file',
): Promise<boolean> {
  try {
    if (kind === 'file') await parent.getFileHandle(name);
    else await parent.getDirectoryHandle(name);
    return true;
  } catch {
    return false;
  }
}

export async function writeBytes(
  parent: FileSystemDirectoryHandle,
  name: string,
  bytes: Uint8Array,
): Promise<void> {
  const handle = await parent.getFileHandle(name, { create: true });
  const writable = await handle.createWritable();
  // Copy into a fresh buffer so byteOffset/length never leak in.
  await writable.write(bytes.slice());
  await writable.close();
}

export async function writeText(
  parent: FileSystemDirectoryHandle,
  name: string,
  text: string,
): Promise<void> {
  await writeBytes(parent, name, new TextEncoder().encode(text));
}

export async function readBytes(
  parent: FileSystemDirectoryHandle,
  name: string,
): Promise<Uint8Array | null> {
  try {
    const handle = await parent.getFileHandle(name);
    const file = await handle.getFile();
    return new Uint8Array(await file.arrayBuffer());
  } catch (err) {
    if (err instanceof DOMException && err.name === 'NotFoundError') return null;
    throw err;
  }
}

export async function readText(
  parent: FileSystemDirectoryHandle,
  name: string,
): Promise<string | null> {
  const bytes = await readBytes(parent, name);
  return bytes ? new TextDecoder().decode(bytes) : null;
}

export async function removeEntry(
  parent: FileSystemDirectoryHandle,
  name: string,
): Promise<void> {
  try {
    await parent.removeEntry(name, { recursive: true });
  } catch (err) {
    if (err instanceof DOMException && err.name === 'NotFoundError') return;
    throw err;
  }
}

export async function dirBytes(dir: FileSystemDirectoryHandle): Promise<number> {
  let total = 0;
  for await (const [name, handle] of dir.entries()) {
    if (handle.kind === 'file') {
      const file = await handle.getFile();
      total += file.size;
    } else {
      total += await dirBytes(handle as FileSystemDirectoryHandle);
    }
  }
  return total;
}

export async function estimateStorage(): Promise<{
  usage?: number;
  quota?: number;
  persisted: boolean;
}> {
  if (!isOpfsAvailable()) return { persisted: false };
  let usage: number | undefined;
  let quota: number | undefined;
  try {
    const est = await navigator.storage.estimate();
    usage = est.usage;
    quota = est.quota;
  } catch {
    // ignore
  }
  let persisted = false;
  try {
    persisted = await navigator.storage.persisted();
  } catch {
    // ignore
  }
  return { usage, quota, persisted };
}

/** Ask the browser to make storage persistent (best effort). */
export async function requestPersistence(): Promise<boolean> {
  if (!isOpfsAvailable()) return false;
  try {
    return await navigator.storage.persist();
  } catch {
    return false;
  }
}
