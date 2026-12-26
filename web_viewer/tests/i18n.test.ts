import { describe, expect, it } from 'vitest';
import en from '~/i18n/en';
import zh from '~/i18n/zh';

/** Flatten a nested catalog to dotted leaf-key paths. */
function keyPaths(node: object, prefix = ''): string[] {
  return Object.entries(node).flatMap(([k, v]) => {
    const path = prefix ? `${prefix}.${k}` : k;
    return v && typeof v === 'object' ? keyPaths(v as object, path) : [path];
  });
}

describe('i18n catalogs (web viewer)', () => {
  it('zh defines exactly the same keys as en', () => {
    expect(keyPaths(zh).sort()).toEqual(keyPaths(en).sort());
  });

  it('no zh value is empty', () => {
    const empty: string[] = [];
    const walk = (node: object, prefix = '') => {
      for (const [k, v] of Object.entries(node)) {
        const path = prefix ? `${prefix}.${k}` : k;
        if (v && typeof v === 'object') walk(v as object, path);
        else if (typeof v === 'string' && v.trim() === '') empty.push(path);
      }
    };
    walk(zh);
    expect(empty).toEqual([]);
  });
});