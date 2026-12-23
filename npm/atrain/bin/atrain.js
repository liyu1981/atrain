#!/usr/bin/env node
// Launch the platform binary. Before executing, check the latest GitHub release
// and upgrade vendor/atrain when a newer build is available. If the network is
// unreachable, fall back to the already-installed binary; fail only when there
// is no local binary at all.
'use strict';
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { ensureLatestBinary, binPath, platformKey, triple } = require('../scripts/release');

async function main() {
  try {
    await ensureLatestBinary({
      checkTimeoutMs: 3000,
      onDownload: (version) => {
        console.error(`atrain: downloading latest release v${version}`);
      },
      onUpgrade: (from, to) => {
        console.error(`atrain: upgraded binary ${from || '(unknown)'} -> ${to}`);
      },
      onFallback: () => {
        // Offline or download failed: silently use the existing binary.
      },
    });
  } catch (err) {
    if (!fs.existsSync(binPath)) {
      console.error('atrain: no binary installed for this platform.');
      console.error(`atrain: latest release check failed: ${err.message}`);
      console.error('');
      if (!triple) {
        console.error(`  no prebuilt binary for ${platformKey}; install from source:`);
      } else {
        console.error(`  node ${path.join(__dirname, '..', 'scripts', 'install.js')}`);
      }
      console.error('  # or download a build: https://github.com/liyu1981/atrain/releases');
      console.error('  # or build from source: cargo install --git https://github.com/liyu1981/atrain atrain-cli');
      process.exit(1);
    }
  }

  if (!fs.existsSync(binPath)) {
    console.error('atrain: no binary installed for this platform.');
    process.exit(1);
  }

  const result = spawnSync(binPath, process.argv.slice(2), { stdio: 'inherit' });
  if (result.error) {
    console.error(`atrain: failed to start binary: ${result.error.message}`);
    process.exit(1);
  }
  process.exit(result.status === null ? 1 : result.status);
}

main();
