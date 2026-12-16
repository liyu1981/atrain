import { describe, expect, it } from 'vitest';
import {
  dedupeShardIndex,
  mediaUrl,
  parseJsonl,
  parseLfsPointer,
  canonicalRepoParam,
  parseRepoInput,
  rawUrl,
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
