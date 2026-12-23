'use strict';
// Shared helpers for the npm wrapper: resolve the latest GitHub release,
// compare it with the locally installed binary, and download/upgrade when newer.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawnSync } = require('node:child_process');

// Rust target triples built by .github/workflows/build.yml per release.
const TARGETS = {
  'linux-x64': 'x86_64-unknown-linux-gnu',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'darwin-arm64': 'aarch64-apple-darwin',
  'win32-x64': 'x86_64-pc-windows-msvc',
};
const REPO = 'liyu1981/atrain';

const platformKey = `${process.platform}-${process.arch}`;
const triple = TARGETS[platformKey];
const exe = process.platform === 'win32' ? 'atrain.exe' : 'atrain';
const vendorDir = path.join(__dirname, '..', 'vendor');
const binPath = path.join(vendorDir, exe);
const versionPath = path.join(vendorDir, 'atrain.version');

function normalizeVersion(v) {
  return String(v || '').trim().replace(/^v/i, '');
}

function parseVersion(v) {
  const s = normalizeVersion(v).split('+')[0];
  const dash = s.indexOf('-');
  const core = dash === -1 ? s : s.slice(0, dash);
  const pre = dash === -1 ? '' : s.slice(dash + 1);
  return {
    core: core.split('.').map((part) => {
      const n = Number.parseInt(part, 10);
      return Number.isNaN(n) ? 0 : n;
    }),
    pre,
  };
}

function comparePre(a, b) {
  if (a === b) return 0;
  if (!a) return 1;
  if (!b) return -1;
  const ap = a.split('.');
  const bp = b.split('.');
  for (let i = 0; i < Math.max(ap.length, bp.length); i += 1) {
    if (ap[i] === undefined) return -1;
    if (bp[i] === undefined) return 1;
    const an = /^\d+$/.test(ap[i]) ? Number(ap[i]) : null;
    const bn = /^\d+$/.test(bp[i]) ? Number(bp[i]) : null;
    if (an !== null && bn !== null) {
      if (an !== bn) return an > bn ? 1 : -1;
    } else if (an !== null) {
      return -1;
    } else if (bn !== null) {
      return 1;
    } else if (ap[i] !== bp[i]) {
      return ap[i] > bp[i] ? 1 : -1;
    }
  }
  return 0;
}

// Returns 1 if a > b, -1 if a < b, 0 if equal.
function compareVersions(a, b) {
  const av = parseVersion(a);
  const bv = parseVersion(b);
  const len = Math.max(av.core.length, bv.core.length);
  for (let i = 0; i < len; i += 1) {
    const an = av.core[i] || 0;
    const bn = bv.core[i] || 0;
    if (an !== bn) return an > bn ? 1 : -1;
  }
  return comparePre(av.pre, bv.pre);
}

// Ask GitHub for the latest release tag via the /releases/latest redirect.
// This avoids the unauthenticated API rate limit.
async function fetchLatestVersion(timeoutMs = 3000) {
  const url = `https://github.com/${REPO}/releases/latest`;
  const res = await fetch(url, {
    redirect: 'manual',
    headers: { 'user-agent': 'atrain-npm' },
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (res.body) res.body.cancel().catch(() => {});
  const location = res.headers.get('location') || res.url || '';
  const match = location.match(/\/releases\/tag\/([^/?#]+)/);
  if (match) return normalizeVersion(decodeURIComponent(match[1]));
  throw new Error(`could not determine latest release from GitHub (HTTP ${res.status})`);
}

function getLocalVersion() {
  if (!fs.existsSync(binPath)) return null;
  try {
    const marker = fs.readFileSync(versionPath, 'utf8').trim();
    if (marker) return normalizeVersion(marker);
  } catch {
    // No marker (e.g. installed by an older wrapper); ask the binary itself.
  }
  const result = spawnSync(binPath, ['--version'], { encoding: 'utf8', timeout: 5000 });
  if (result.status === 0 && result.stdout) {
    const match = result.stdout.match(/atrain\s+v?([0-9][^\s]*)/i);
    if (match) return normalizeVersion(match[1]);
  }
  return null;
}

function writeVersionMarker(version) {
  const tmp = `${versionPath}.${process.pid}.tmp`;
  fs.mkdirSync(vendorDir, { recursive: true });
  fs.writeFileSync(tmp, `${normalizeVersion(version)}\n`);
  try {
    fs.renameSync(tmp, versionPath);
  } catch (err) {
    fs.rmSync(tmp, { force: true });
    throw err;
  }
}

async function downloadAndInstall(version, timeoutMs = 120000) {
  if (!triple) throw new Error(`no prebuilt binary for ${platformKey}`);
  const clean = normalizeVersion(version);
  const url =
    `https://github.com/${REPO}/releases/download/v${clean}/atrain-${clean}-${triple}.tar.gz`;
  const res = await fetch(url, {
    redirect: 'follow',
    headers: { 'user-agent': 'atrain-npm' },
    signal: AbortSignal.timeout(timeoutMs),
  });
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
    const staged = path.join(vendorDir, `${exe}.${process.pid}.tmp`);
    fs.copyFileSync(exePath, staged);
    if (process.platform !== 'win32') fs.chmodSync(staged, 0o755);
    try {
      fs.renameSync(staged, binPath);
    } catch {
      // Windows can refuse to replace an existing file in one step.
      fs.rmSync(binPath, { force: true });
      fs.renameSync(staged, binPath);
    }
    writeVersionMarker(clean);
    return url;
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

// Ensure the local binary exists and is the latest GitHub release.
// Network/download failures fall back to an existing binary when present.
async function ensureLatestBinary({
  checkTimeoutMs = 3000,
  downloadTimeoutMs = 120000,
  onDownload = () => {},
  onUpgrade = () => {},
  onFallback = () => {},
} = {}) {
  if (!triple) {
    return { supported: false, version: getLocalVersion(), upgraded: false };
  }

  let latest;
  try {
    latest = await fetchLatestVersion(checkTimeoutMs);
  } catch (err) {
    if (fs.existsSync(binPath)) {
      onFallback(err, getLocalVersion());
      return { supported: true, version: getLocalVersion(), upgraded: false, offline: true };
    }
    throw err;
  }

  const local = getLocalVersion();
  const needsInstall = !local || compareVersions(latest, local) > 0;
  if (!needsInstall) {
    return { supported: true, version: local, latest, upgraded: false };
  }

  try {
    onDownload(latest);
    const url = await downloadAndInstall(latest, downloadTimeoutMs);
    onUpgrade(local, latest, url);
    return { supported: true, version: latest, latest, upgraded: true };
  } catch (err) {
    if (fs.existsSync(binPath)) {
      onFallback(err, local);
      return { supported: true, version: local, latest, upgraded: false, offline: true, error: err };
    }
    throw err;
  }
}

module.exports = {
  REPO,
  TARGETS,
  platformKey,
  triple,
  exe,
  vendorDir,
  binPath,
  versionPath,
  normalizeVersion,
  compareVersions,
  fetchLatestVersion,
  getLocalVersion,
  downloadAndInstall,
  ensureLatestBinary,
};
