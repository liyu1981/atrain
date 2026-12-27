import { describe, expect, it } from 'vitest';
import en from '~/i18n/en';
import zh from '~/i18n/zh';
import zhHant from '~/i18n/zh-Hant';
import ja from '~/i18n/ja';
import ko from '~/i18n/ko';
import pt from '~/i18n/pt';
import es from '~/i18n/es';
import fr from '~/i18n/fr';
import de from '~/i18n/de';
import ru from '~/i18n/ru';
import sv from '~/i18n/sv';
import da from '~/i18n/da';
import no from '~/i18n/no';
import fi from '~/i18n/fi';
import is from '~/i18n/is';

/** Flatten a nested catalog to dotted leaf-key paths. */
function keyPaths(node: object, prefix = ''): string[] {
  return Object.entries(node).flatMap(([k, v]) => {
    const path = prefix ? `${prefix}.${k}` : k;
    return v && typeof v === 'object' ? keyPaths(v as object, path) : [path];
  });
}

const CATALOGS: [string, object][] = [
  ['zh', zh],
  ['zh-Hant', zhHant],
  ['ja', ja],
  ['ko', ko],
  ['pt', pt],
  ['es', es],
  ['fr', fr],
  ['de', de],
  ['ru', ru],
  ['sv', sv],
  ['da', da],
  ['no', no],
  ['fi', fi],
  ['is', is],
];

describe('i18n catalogs (web viewer)', () => {
  for (const [name, catalog] of CATALOGS) {
    it(`${name} defines exactly the same keys as en`, () => {
      expect(keyPaths(catalog).sort()).toEqual(keyPaths(en).sort());
    });

    it(`no ${name} value is empty`, () => {
      const empty: string[] = [];
      const walk = (node: object, prefix = '') => {
        for (const [k, v] of Object.entries(node)) {
          const path = prefix ? `${prefix}.${k}` : k;
          if (v && typeof v === 'object') walk(v as object, path);
          else if (typeof v === 'string' && v.trim() === '') empty.push(path);
        }
      };
      walk(catalog);
      expect(empty).toEqual([]);
    });
  }
});