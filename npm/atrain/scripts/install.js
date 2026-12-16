#!/usr/bin/env node
// postinstall: download the GitHub release tarball for this platform and
// install the binary into vendor/atrain. Failures are non-fatal (the launcher
// prints guidance when the binary is missing), so `npm install` never breaks
// over a missing release or an unsupported platform.
'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

// Rust target triples built by .github/workflows/build.yml per release.
const TARGETS = {
  'linux-x64': 'x86_64-unknown-linux-gnu',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'darwin-arm64': 'aarch64-apple-darwin',
  'win32-x64': 'x86_64-pc-windows-msvc',
};
const REPO = 'liyu1981/atrain';
const pkg = require('../package.json');

const platformKey = `${process.platform}-${process.arch}`;
const triple = TARGETS[platformKey];
const exe = process.platform === 'win32' ? 'atrain.exe' : 'atrain';
const vendorDir = path.join(__dirname, '..', 'vendor');
const binPath = path.join(vendorDir, exe);

if (!triple) {
  console.warn(`atrain: no prebuilt binary for ${platformKey}; install from source instead:`);
  console.warn('  cargo install --git https://github.com/liyu1981/atrain atrain-cli');
  process.exit(0);
}
if (fs.existsSync(binPath)) {
  console.log(`atrain: ${platformKey} binary already installed; skipping download.`);
  process.exit(0);
}

const url = `https://github.com/${REPO}/releases/download/v${pkg.version}/atrain-${pkg.version}-${triple}.tar.gz`;

async function main() {
  console.log(`atrain: downloading ${url}`);
  const res = await fetch(url, { redirect: 'follow' });
  if (!res.ok) throw new Error(`download failed: HTTP ${res.status} ${url}`);
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'atrain-npm-'));
  try {
    const tarball = path.join(tmp, 'atrain.tar.gz');
    fs.writeFileSync(tarball, Buffer.from(await res.arrayBuffer()));
    // The tarball holds atrain-<version>-<triple>/atrain; strip the top dir.
    execFileSync('tar', ['-xzf', tarball, '--strip-components', '1', '-C', tmp]);
    const exePath = path.join(tmp, exe);
    if (!fs.existsSync(exePath)) throw new Error('tarball did not contain the atrain binary');
    fs.mkdirSync(vendorDir, { recursive: true });
    fs.copyFileSync(exePath, binPath);
    if (process.platform !== 'win32') fs.chmodSync(binPath, 0o755);
    console.log(`atrain: installed ${platformKey} binary to vendor/atrain`);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.warn(`atrain: ${err.message}`);
  console.warn('atrain: run `node scripts/install.js` later, or install from source/releases.');
});