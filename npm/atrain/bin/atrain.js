#!/usr/bin/env node
// Launch the platform binary downloaded by scripts/install.js (postinstall).
// Keeps `npx @liyu1981/atrain …` working without bundling binaries in the tarball.
'use strict';
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const exe = process.platform === 'win32' ? 'atrain.exe' : 'atrain';
const bin = path.join(__dirname, '..', 'vendor', exe);

if (!fs.existsSync(bin)) {
  console.error('atrain: no binary installed for this platform.');
  console.error('');
  console.error(`  node ${path.join(__dirname, '..', 'scripts', 'install.js')}`);
  console.error('  # or download a build: https://github.com/liyu1981/atrain/releases');
  console.error('  # or build from source: cargo install --git https://github.com/liyu1981/atrain atrain-cli');
  process.exit(1);
}

const result = spawnSync(bin, process.argv.slice(2), { stdio: 'inherit' });
if (result.error) {
  console.error(`atrain: failed to start binary: ${result.error.message}`);
  process.exit(1);
}
process.exit(result.status === null ? 1 : result.status);