#!/usr/bin/env node
// postinstall: download the latest GitHub release tarball for this platform and
// install the binary into vendor/atrain (upgrading an existing older copy).
// Failures are non-fatal (the launcher prints guidance when the binary is
// missing), so `npm install` never breaks over a missing release or offline
// network.
'use strict';
const { ensureLatestBinary, platformKey, triple } = require('./release');

if (!triple) {
  console.warn(`atrain: no prebuilt binary for ${platformKey}; install from source instead:`);
  console.warn('  cargo install --git https://github.com/liyu1981/atrain atrain-cli');
  process.exit(0);
}

async function main() {
  const result = await ensureLatestBinary({
    checkTimeoutMs: 5000,
    onDownload: (version) => {
      console.log(`atrain: downloading latest release v${version} for ${platformKey}`);
    },
    onUpgrade: (from, to) => {
      if (from) console.log(`atrain: upgraded ${platformKey} binary ${from} -> ${to}`);
      else console.log(`atrain: installed ${platformKey} binary ${to} to vendor/atrain`);
    },
    onFallback: (err, version) => {
      console.warn(`atrain: using existing binary ${version || ''} (${err.message})`);
    },
  });
  if (!result.upgraded && !result.offline) {
    console.log(`atrain: ${platformKey} binary ${result.version} is up to date.`);
  }
}

main().catch((err) => {
  console.warn(`atrain: ${err.message}`);
  console.warn('atrain: run `node scripts/install.js` later, or install from source/releases.');
});
