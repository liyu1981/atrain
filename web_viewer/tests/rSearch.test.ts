import { describe, expect, it } from 'vitest';
import { parseRSearch } from '../src/app/rSearch';

describe('parseRSearch tab whitelist', () => {
  it('keeps every registered tab', () => {
    for (const tab of ['timeline', 'stats', 'sessions', 'commits'] as const) {
      expect(parseRSearch({ tab }).tab).toBe(tab);
    }
  });

  it('falls back to the first tab for unknown or retired tabs', () => {
    // `search` retired into a dialog; `dashboard` predates the tab strip.
    expect(parseRSearch({ tab: 'dashboard' }).tab).toBe('timeline');
    expect(parseRSearch({ tab: 'search' }).tab).toBe('timeline');
    expect(parseRSearch({}).tab).toBe('timeline');
  });
});
