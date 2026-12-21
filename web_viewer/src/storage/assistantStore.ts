// Per-repo assistant identity. The viewer can have several repos cached, and
// each should keep its own assistant conversation history, so ReAgent's
// `storagePrefix` must be namespaced per repo — but NOT per ref/sha: Update
// moves a repo to a new sha and the conversation has to survive. The id is
// generated once (when the repo's cache is first created) and persisted in
// OPFS (`assistants.json` at the web root), then reused forever.
import { getWebRoot, readText, writeText } from './opfs';

const FILE = 'assistants.json';

type Map = Record<string, string>;

async function readMap(): Promise<Map> {
  const root = await getWebRoot(false);
  const text = await readText(root, FILE);
  return text ? (JSON.parse(text) as Map) : {};
}

/** Stable hex id for contexts without OPFS (deterministic, per address). */
function deterministicId(key: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

/**
 * The assistant conversation namespace id for `host/owner/repo`: created on
 * first use, stored in OPFS, stable across refs and updates. Falls back to a
 * deterministic id when OPFS is unavailable.
 */
export async function assistantIdFor(
  host: string,
  owner: string,
  repo: string,
): Promise<string> {
  const key = `${host}/${owner}/${repo}`;
  try {
    const map = await readMap();
    const existing = map[key];
    if (existing !== undefined) return existing;
    const id = crypto.randomUUID();
    map[key] = id;
    const root = await getWebRoot(true);
    await writeText(root, FILE, JSON.stringify(map, null, 2));
    return id;
  } catch {
    return deterministicId(key);
  }
}

/** The ReAgent storage prefix for a repo id (keeps the viewer namespace). */
export function assistantPrefix(id: string): string {
  return `atrain-web-viewer-${id}`;
}