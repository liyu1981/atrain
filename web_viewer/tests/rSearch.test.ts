import { describe, expect, it } from 'vitest';
import { parseRSearch } from '../src/app/rSearch';

describe('parseRSearch tab whitelist', () => {
  it('keeps every registered tab, links included', () => {
    for (const tab of ['stats', 'sessions', 'commits', 'search'] as const) {
      expect(parseRSearch({ tab }).tab).toBe(tab);
    }
  });

  it('falls back to stats for unknown or retired tabs', () => {
    expect(parseRSearch({ tab: 'dashboard' }).tab).toBe('stats');
    expect(parseRSearch({}).tab).toBe('stats');
  });
});
