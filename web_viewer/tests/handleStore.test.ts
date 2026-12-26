import 'fake-indexeddb/auto';
import { afterEach, describe, expect, it } from 'vitest';
import {
  deleteFolderRecord,
  findRecordForHandle,
  getFolderRecord,
  listFolderRecords,
  mintFolderUid,
  saveFolderRecord,
  type FolderHandleRecord,
} from '../src/storage/handleStore';

// Test doubles for FileSystemDirectoryHandle. Stored records must survive
// structured clone, and functions do not — so stored doubles are plain
// objects (the stored clone loses isSameEntry, as a naive clone would), while
// the *fresh* pick carries the comparator. findRecordForHandle then matches
// through the fresh handle's isSameEntry, exactly as the real fallback path.
function plainDir(name: string, token: string) {
  return { kind: 'directory' as const, name, token };
}
function freshDir(name: string, token: string): FileSystemDirectoryHandle {
  return {
    ...plainDir(name, token),
    isSameEntry: async (other: { token?: string } | null | undefined) =>
      other?.token === token,
  } as unknown as FileSystemDirectoryHandle;
}
function storedDir(name: string, token: string): FileSystemDirectoryHandle {
  return plainDir(name, token) as unknown as FileSystemDirectoryHandle;
}

function record(uid: string, handle: FileSystemDirectoryHandle): FolderHandleRecord {
  return { uid, name: handle.name, handle, addedAt: 1 };
}

afterEach(async () => {
  // Clear the registry through the public API; the connection stays open
  // (deleting the database mid-suite would block on it).
  for (const rec of await listFolderRecords()) await deleteFolderRecord(rec.uid);
});

describe('handleStore', () => {
  it('mints distinct uids', () => {
    const uids = new Set(Array.from({ length: 50 }, () => mintFolderUid()));
    expect(uids.size).toBeGreaterThan(1);
    for (const uid of uids) expect(uid).toMatch(/^[0-9a-f]{8}$/);
  });

  it('saves, lists, gets, and deletes records', async () => {
    await saveFolderRecord(record('aaaa1111', storedDir('repo-a', 'tok-a')));
    await saveFolderRecord(record('bbbb2222', storedDir('repo-b', 'tok-b')));

    const all = await listFolderRecords();
    expect(all.map((r) => r.uid).sort()).toEqual(['aaaa1111', 'bbbb2222']);

    const one = await getFolderRecord('bbbb2222');
    expect(one?.name).toBe('repo-b');

    await deleteFolderRecord('aaaa1111');
    expect(await getFolderRecord('aaaa1111')).toBeNull();
    expect((await listFolderRecords()).length).toBe(1);
  });

  it('matches the same folder across picks (uid reuse)', async () => {
    await saveFolderRecord(record('cccc3333', storedDir('shared-name', 'tok-1')));
    // A fresh pick of the same folder: same token, different object identity.
    const match = await findRecordForHandle(freshDir('shared-name', 'tok-1'));
    expect(match?.uid).toBe('cccc3333');
  });

  it('does not match a different folder with the same leaf name', async () => {
    await saveFolderRecord(record('dddd4444', storedDir('dup-name', 'tok-x')));
    const fresh = freshDir('dup-name', 'tok-y');
    expect(await findRecordForHandle(fresh)).toBeNull();
  });

  it('returns null for an empty registry', async () => {
    expect(await findRecordForHandle(freshDir('anything', 'tok-z'))).toBeNull();
  });
});