// Pure-logic test for the combobox filter helper.
import { describe, expect, it } from 'vitest';
import { filterPickerItems } from '../src/components/Picker';

const ITEMS = [
  { value: '', label: 'All committers' },
  { value: 'aaaa1111bbbb2222', label: 'Ada Lovelace <ada@example.com> (aaaa111)' },
  { value: 'cccc3333dddd4444', label: 'Grace Hopper <grace@example.com> (cccc333)' },
];

describe('filterPickerItems', () => {
  it('returns everything for an empty query', () => {
    expect(filterPickerItems(ITEMS, '')).toHaveLength(3);
    expect(filterPickerItems(ITEMS, '   ')).toHaveLength(3);
  });

  it('matches label substrings case-insensitively', () => {
    const out = filterPickerItems(ITEMS, 'grace');
    expect(out.map((i) => i.value)).toEqual(['cccc3333dddd4444']);
  });

  it('matches value substrings too (hash search)', () => {
    const out = filterPickerItems(ITEMS, 'AAAA1111'.toLowerCase());
    expect(out.map((i) => i.value)).toEqual(['aaaa1111bbbb2222']);
  });

  it('returns nothing when no option matches', () => {
    expect(filterPickerItems(ITEMS, 'zzz')).toEqual([]);
  });
});
