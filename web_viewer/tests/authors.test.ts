// Pure-logic tests for the registered-committer parser and URL param.
import { describe, expect, it } from 'vitest';
import { authorLabel, parseAuthors } from '../src/app/authors';
import { parseRSearch } from '../src/app/rSearch';

const TOML = `
manifest_version = 1

# an author with a missing hash is dropped
[[authors]]
name = "No Hash"
email = "no@example.com"

[[authors]]
name = "Ada Lovelace"
email = "ada@example.com"
hash = "8c74fff3abcdef"

[sources]
kind = "pi"
`;

describe('parseAuthors', () => {
  it('reads registered authors and drops hashless blocks', () => {
    const authors = parseAuthors(TOML);
    expect(authors).toEqual([
      { name: 'Ada Lovelace', email: 'ada@example.com', hash: '8c74fff3abcdef' },
    ]);
  });

  it('is null-safe', () => {
    expect(parseAuthors(null)).toEqual([]);
    expect(parseAuthors(undefined)).toEqual([]);
  });

  it('labels with name, email and hash7', () => {
    const [a] = parseAuthors(TOML);
    expect(authorLabel(a)).toBe('Ada Lovelace <ada@example.com> (8c74fff)');
  });
});

describe('rSearch committer param', () => {
  it('round-trips through parseRSearch', () => {
    const rs = parseRSearch({ committer: '8c74fff3abcdef', tab: 'sessions' });
    expect(rs.committer).toBe('8c74fff3abcdef');
    expect(parseRSearch({}).committer).toBeUndefined();
  });
});
