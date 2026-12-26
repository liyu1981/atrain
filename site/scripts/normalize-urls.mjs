// Post-build URL normalization.
//
// Astro's `build.format: 'directory'` emits `/docs/installation/index.html`, but
// the historical site (and its canonical URLs / inbound links) uses
// `/docs/installation.html`. This renames directory-index outputs to `.html`
// files, while KEEPING:
//   - dist/index.html            (site root)
//   - dist/<locale>/index.html   (locale roots, e.g. /zh/ — a directory by design)
//
// Run automatically after `astro build` (see package.json "build" script).
import { readdirSync, statSync, renameSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import localeConfig from '../src/i18n/locales.json' with { type: 'json' };

const DIST = fileURLToPath(new URL('../dist', import.meta.url));
const LOCALES = new Set(localeConfig.map(({ code }) => code).filter((code) => code !== 'en'));
const INDEX = 'index.html';

function findIndexFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) out.push(...findIndexFiles(full));
    else if (entry === INDEX) out.push(full);
  }
  return out;
}

let renamed = 0;
for (const file of findIndexFiles(DIST)) {
  const rel = relative(DIST, file);
  // Directory portion, e.g. 'docs/installation', 'zh', or '' for the root.
  const dir = rel.slice(0, -INDEX.length).replace(/\/$/, '');
  if (dir === '') continue; // root index.html
  if (LOCALES.has(dir)) continue; // locale root (/zh/) stays a directory
  const target = join(DIST, `${dir}.html`);
  renameSync(file, target);
  console.log(`  normalized ${rel} → ${dir}.html`);
  renamed++;
}
console.log(`normalize-urls: renamed ${renamed} file(s)`);
