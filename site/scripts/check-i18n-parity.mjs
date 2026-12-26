// i18n catalog parity check.
//
// Every locale catalog (src/i18n/<locale>.json) must have exactly the same key
// structure as English (src/i18n/en.json) — no missing keys (which would fall
// back to English mid-sentence) and no orphan keys (dead translations). Run as
// part of CI / `pnpm --dir site check`.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const I18N_DIR = fileURLToPath(new URL('../src/i18n', import.meta.url));

function flatten(obj, prefix = '') {
  return Object.entries(obj).flatMap(([k, v]) => {
    const path = prefix ? `${prefix}.${k}` : k;
    return v && typeof v === 'object' && !Array.isArray(v) ? flatten(v, path) : [path];
  });
}

const read = (name) => JSON.parse(readFileSync(`${I18N_DIR}/${name}`, 'utf8'));
const enKeys = new Set(flatten(read('en.json')));
const locales = readdirSync(I18N_DIR)
  .filter((f) => f.endsWith('.json') && f !== 'en.json')
  .map((f) => f.replace(/\.json$/, ''));

let failed = false;
for (const locale of locales) {
  const localeKeys = new Set(flatten(read(`${locale}.json`)));
  const missing = [...enKeys].filter((k) => !localeKeys.has(k));
  const extra = [...localeKeys].filter((k) => !enKeys.has(k));
  if (missing.length || extra.length) {
    failed = true;
    console.error(`${locale}.json parity FAILED:`);
    if (missing.length) console.error(`  missing (${missing.length}): ${missing.join(', ')}`);
    if (extra.length) console.error(`  extra (${extra.length}): ${extra.join(', ')}`);
  } else {
    console.log(`${locale}.json parity OK (${enKeys.size} keys)`);
  }
}
process.exit(failed ? 1 : 0);