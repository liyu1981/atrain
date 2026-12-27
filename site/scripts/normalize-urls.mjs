// Post-build URL normalization.
//
// Astro's `build.format: 'directory'` emits `/docs/installation/index.html`, but
// the historical site (and its canonical URLs / inbound links) uses
// `/docs/installation.html`. This renames directory-index outputs to `.html`
// files, while KEEPING:
//   - dist/index.html            (site root)
//   - dist/<locale>/index.html   (locale roots, e.g. /zh/ — a directory by design)
//   - dist/app/index.html        (web viewer SPA — served at /atrain/app/)
//
// The SPA (staged from website/app/ into public/app/) is a client-routed app
// published under a directory URL, so its index.html must NOT be renamed: the
// router's basepath is /atrain/app and deep links rely on real files there
// (see web_viewer/scripts/deploy-site.sh). Detected by the `_shell.html`
// sibling emitted by the viewer's build, so a different mount path is covered.
//
// Run automatically after `astro build` (see package.json "build" script).
import { existsSync, readdirSync, statSync, renameSync } from 'node:fs';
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
  if (existsSync(join(DIST, dir, '_shell.html'))) continue; // SPA shell dir (/app/)
  const target = join(DIST, `${dir}.html`);
  renameSync(file, target);
  console.log(`  normalized ${rel} → ${dir}.html`);
  renamed++;
}
console.log(`normalize-urls: renamed ${renamed} file(s)`);
