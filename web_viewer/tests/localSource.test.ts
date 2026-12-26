import { describe, expect, it } from 'vitest';
import {
  assertNotLfsPointer,
  fetchLocalCatalogs,
  folderRepoRef,
  isFolderRef,
  readArchiveBytes,
  readArchiveText,
  readFolderBranch,
  validateArchive,
} from '../src/hosts/local';

// Minimal in-memory stand-in for FileSystemDirectoryHandle: just enough of
// getDirectoryHandle/getFileHandle/getFile for hosts/local.ts. Missing
// entries throw a NotFoundError-shaped DOMException, like the real API.
interface FakeEntry {
  kind: 'file' | 'directory';
}
interface FakeFile extends FakeEntry {
  kind: 'file';
  data: Uint8Array;
}
interface FakeDir extends FakeEntry {
  kind: 'directory';
  name: string;
  children: Map<string, FakeEntry>;
}

function notFound(name: string): DOMException {
  const err = new DOMException(`Failed to execute 'x' on 'y': ${name} not found`, 'NotFoundError');
  return err;
}

function dir(name: string, children: Record<string, FakeEntry> = {}): FakeDir {
  return { kind: 'directory', name, children: new Map(Object.entries(children)) };
}
function file(data: string | Uint8Array): FakeFile {
  const bytes = typeof data === 'string' ? new TextEncoder().encode(data) : data;
  return { kind: 'file', data: bytes };
}

function asHandle(d: FakeDir): FileSystemDirectoryHandle {
  const handle: any = {
    kind: 'directory',
    name: d.name,
    async getDirectoryHandle(name: string) {
      const child = d.children.get(name);
      if (!child) throw notFound(name);
      if (child.kind !== 'directory') throw notFound(name);
      return asHandle(child as FakeDir);
    },
    async getFileHandle(name: string) {
      const child = d.children.get(name);
      if (!child) throw notFound(name);
      if (child.kind !== 'file') throw notFound(name);
      const f = child as FakeFile;
      return {
        kind: 'file',
        name,
        async getFile() {
          return {
            async arrayBuffer() {
              return f.data.buffer.slice(f.data.byteOffset, f.data.byteOffset + f.data.byteLength);
            },
            async text() {
              return new TextDecoder().decode(f.data);
            },
          };
        },
      };
    },
  };
  return handle as FileSystemDirectoryHandle;
}

function archiveFolder(overrides: Record<string, FakeEntry> = {}): FakeDir {
  return dir('my-repo', {
    atrain: dir('atrain', {
      'atrain.index.jsonl': file(''),
      ...overrides,
    }),
    '.git': dir('.git', { HEAD: file('ref: refs/heads/main\n') }),
  });
}

describe('hosts/local', () => {
  it('classifies folder refs', () => {
    expect(isFolderRef('folder')).toBe(true);
    expect(isFolderRef('github.com')).toBe(false);
    const ref = folderRepoRef('abcd1234');
    expect(ref).toEqual({ host: 'folder', owner: 'abcd1234', repo: 'abcd1234', ref: 'HEAD' });
  });

  it('validates archives', async () => {
    await expect(validateArchive(asHandle(archiveFolder()))).resolves.toBeUndefined();
    await expect(validateArchive(asHandle(dir('empty')))).rejects.toThrow(/not an atrain archive/);
    await expect(
      validateArchive(asHandle(dir('x', { atrain: dir('atrain', {}) }))),
    ).rejects.toThrow(/missing atrain\/atrain.index.jsonl/);
  });

  it('reads text and bytes, null when absent', async () => {
    const root = asHandle(archiveFolder({ 'atrain.toml': file('name = "x"') }));
    expect(await readArchiveText(root, 'atrain/atrain.toml')).toBe('name = "x"');
    expect(await readArchiveText(root, 'atrain/nope.jsonl')).toBeNull();
    const bytes = await readArchiveBytes(root, 'atrain/atrain.toml');
    expect(bytes && new TextDecoder().decode(bytes)).toBe('name = "x"');
    expect(await readArchiveBytes(root, 'missing')).toBeNull();
  });

  it('reads the branch from .git/HEAD', async () => {
    expect(await readFolderBranch(asHandle(archiveFolder()))).toBe('main');
    const detached = archiveFolder();
    (detached.children.get('.git') as FakeDir).children.set('HEAD', file('0123456789abcdef\n'));
    expect(await readFolderBranch(asHandle(detached))).toBeNull();
    expect(await readFolderBranch(asHandle(dir('nogit')))).toBeNull();
  });

  it('guards against LFS pointer files', () => {
    const pointer = new TextEncoder().encode(
      'version https://git-lfs.github.com/spec/v1\noid sha256:' + 'a'.repeat(64) + '\nsize 12345\n',
    );
    expect(() => assertNotLfsPointer(pointer, 'atrain/shards/x.zst')).toThrow(/git lfs pull/);
    const real = new TextEncoder().encode('not a pointer at all');
    expect(() => assertNotLfsPointer(real, 'atrain/shards/y.zst')).not.toThrow();
    const big = new Uint8Array(2048);
    expect(() => assertNotLfsPointer(big, 'atrain/shards/z.zst')).not.toThrow();
  });

  it('reads catalogs from the folder', async () => {
    const index = [
      { shard_id: 's1', path: 'atrain/shards/s1.zst', file_sha256: 'h1' },
      { shard_id: 's1', path: 'atrain/shards/s1.zst', file_sha256: 'h2' },
    ];
    const sessions = [
      { session_id: 'x', shard: 'atrain/shards/s1.zst', shard_id: 's1', source_kind: 'pig' },
    ];
    const root = asHandle(
      archiveFolder({
        'atrain.index.jsonl': file(index.map((e) => JSON.stringify(e)).join('\n')),
        'atrain.sessions.jsonl': file(sessions.map((e) => JSON.stringify(e)).join('\n')),
      }),
    );
    const ref = folderRepoRef('abcd1234');
    const catalogs = await fetchLocalCatalogs(ref, root);
    expect(catalogs.index).toHaveLength(1); // deduped
    expect(catalogs.sessions).toHaveLength(1);
    expect(catalogs.toml).toBeNull();
    await expect(fetchLocalCatalogs(ref, asHandle(dir('x')))).rejects.toThrow(/no atrain archive/);
  });
});