import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  NotFoundError,
  dedupeShardIndex,
  isSha,
  mediaUrl,
  parseJsonl,
  parseLfsPointer,
  canonicalRepoParam,
  parseRepoInput,
  rawUrl,
  resolveSha,
} from '../src/hosts';

describe('repo input parsing', () => {
  it('accepts owner/repo and GitHub URLs with refs', () => {
    expect(parseRepoInput('liyu1981/atrain')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'atrain',
      ref: 'HEAD',
    });
    expect(parseRepoInput('https://github.com/liyu1981/atrain')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'atrain',
      ref: 'HEAD',
    });
    expect(parseRepoInput('https://github.com/liyu1981/atrain/tree/feature/x')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'atrain',
      ref: 'feature/x',
    });
    expect(parseRepoInput('git@github.com:liyu1981/atrain.git')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'atrain',
      ref: 'HEAD',
    });
    // Host-qualified canonical form (R1/R3).
    expect(parseRepoInput('github.com/liyu1981/atrain')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'atrain',
      ref: 'HEAD',
    });
    // Unknown forges never silently guess github.
    expect(parseRepoInput('gitlab.com/liyu1981/atrain')).toBeNull();
    expect(canonicalRepoParam(parseRepoInput('liyu1981/atrain')!)).toBe(
      'github.com/liyu1981/atrain',
    );
    expect(parseRepoInput('not a repo')).toBeNull();
    expect(parseRepoInput('')).toBeNull();
  });

  it('builds raw and media URLs', () => {
    const ref = { host: 'github.com', owner: 'liyu1981', repo: 'atrain', ref: 'HEAD' };
    expect(rawUrl(ref, 'atrain/atrain.toml')).toBe(
      'https://raw.githubusercontent.com/liyu1981/atrain/HEAD/atrain/atrain.toml',
    );
    expect(mediaUrl(ref, 'atrain/shards/x.jsonl.zst')).toBe(
      'https://media.githubusercontent.com/media/liyu1981/atrain/HEAD/atrain/shards/x.jsonl.zst',
    );
  });

  it('parses owner/repo@branch sugar (slashes allowed, sha passthrough)', () => {
    expect(parseRepoInput('liyu1981/suwu@branch_a')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'suwu',
      ref: 'branch_a',
    });
    expect(parseRepoInput('github.com/liyu1981/suwu@feature/x')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'suwu',
      ref: 'feature/x',
    });
    // A sha-like suffix is just a ref; /r treats it as already pinned.
    expect(parseRepoInput('liyu1981/atrain@0123456789abcdef')).toEqual({
      host: 'github.com',
      owner: 'liyu1981',
      repo: 'atrain',
      ref: '0123456789abcdef',
    });
    // tree/ URLs keep normalizing to the same ref slot.
    expect(parseRepoInput('https://github.com/o/r/tree/dev@x')?.ref).toBe('x');
    // An empty branch suffix is invalid, not a silent HEAD.
    expect(parseRepoInput('liyu1981/atrain@')).toBeNull();
  });

  it('keeps slashes in branch refs literal in raw/media URLs', () => {
    const ref = { host: 'github.com', owner: 'o', repo: 'r', ref: 'feature/x' };
    expect(rawUrl(ref, 'atrain/atrain.toml')).toBe(
      'https://raw.githubusercontent.com/o/r/feature/x/atrain/atrain.toml',
    );
    expect(mediaUrl(ref, 'atrain/pack.zst')).toBe(
      'https://media.githubusercontent.com/media/o/r/feature/x/atrain/pack.zst',
    );
  });
});

describe('resolveSha', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  const repo = { host: 'github.com', owner: 'o', repo: 'r' };

  it('classifies bare shas', () => {
    expect(isSha('0123456789abcdef')).toBe(true);
    expect(isSha('HEAD')).toBe(false);
    expect(isSha('branch_a')).toBe(false);
    expect(isSha('feature/x')).toBe(false);
  });

  it('resolves the default branch head when no ref is given', async () => {
    const fetchMock = vi.fn(async (_input: RequestInfo | URL) =>
      Response.json([{ sha: 'def456' }], { status: 200 }),
    );
    vi.stubGlobal('fetch', fetchMock);
    expect(await resolveSha(repo)).toBe('def456');
    expect(fetchMock.mock.calls[0][0]).toBe('https://api.github.com/repos/o/r/commits?per_page=1');
  });

  it('resolves a branch ref via /commits/<ref>', async () => {
    const fetchMock = vi.fn(
      async (_input: RequestInfo | URL) => Response.json({ sha: 'abc123' }, { status: 200 }),
    );
    vi.stubGlobal('fetch', fetchMock);
    expect(await resolveSha({ ...repo, ref: 'branch_a' })).toBe('abc123');
    expect(fetchMock.mock.calls[0][0]).toBe('https://api.github.com/repos/o/r/commits/branch_a');
  });

  it('passes a bare sha through without any fetch', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    expect(await resolveSha({ ...repo, ref: '0123456789abcdef' })).toBe('0123456789abcdef');
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('throws NotFoundError for a missing branch, generic error otherwise', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(null, { status: 404 })));
    await expect(resolveSha({ ...repo, ref: 'nope' })).rejects.toBeInstanceOf(NotFoundError);
    vi.stubGlobal('fetch', vi.fn(async () => new Response(null, { status: 403 })));
    await expect(resolveSha({ ...repo, ref: 'nope' })).rejects.toThrow(/HTTP 403/);
    // The default-branch call keeps its pre-existing generic 404 behavior.
    vi.stubGlobal('fetch', vi.fn(async () => new Response(null, { status: 404 })));
    await expect(resolveSha(repo)).rejects.toThrow(/HTTP 404/);
  });
});

describe('LFS pointers', () => {
  it('parses pointer files and ignores ordinary content', () => {
    const text =
      'version https://git-lfs.github.com/spec/v1\n' +
      'oid sha256:c07a7d172d871d44b6de36380329ddccd832cedf56d1ac4c317c31cba273664d\n' +
      'size 3985502\n';
    expect(parseLfsPointer(text)).toEqual({
      oid: 'c07a7d172d871d44b6de36380329ddccd832cedf56d1ac4c317c31cba273664d',
      size: 3985502,
    });
    expect(parseLfsPointer('\x28\xb5\x2f\xfd fake zstd bytes')).toBeNull();
  });
});

describe('catalog helpers', () => {
  it('dedupes shard index by shard_id (later lines win) and sorts', () => {
    const jsonl = [
      { shard_id: 'b', file_sha256: 'old', path: 'p-b' },
      { shard_id: 'a', file_sha256: 'h-a', path: 'p-a' },
      { shard_id: 'b', file_sha256: 'new', path: 'p-b2' },
    ]
      .map((o) => JSON.stringify(o))
      .join('\n');
    const entries = dedupeShardIndex(parseJsonl(jsonl));
    expect(entries.map((e) => e.shard_id)).toEqual(['a', 'b']);
    expect(entries[1].file_sha256).toBe('new');
  });
});
