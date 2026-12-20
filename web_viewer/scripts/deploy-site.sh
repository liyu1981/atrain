#!/usr/bin/env bash
# Stage the web viewer as a static SPA inside the marketing site so GitHub
# Pages serves it at /atrain/app/ (site root /atrain/ + app/ in the artifact).
#
# Output: website/app/ (generated — gitignored). Deployed by .github/workflows/pages.yml.
set -euo pipefail
cd "$(dirname "$0")/../.."

REPO_ROOT="$PWD"
OUT="$REPO_ROOT/website/app"

# The FTS5-enabled wa-sqlite build is committed (vendor/wa-sqlite/dist) because
# the npm prebuilt lacks FTS5. Fail loudly rather than with a bundler error.
if [ ! -f web_viewer/vendor/wa-sqlite/dist/wa-sqlite-async.mjs ]; then
  echo "error: web_viewer/vendor/wa-sqlite/dist/wa-sqlite-async.{mjs,wasm} is missing" >&2
  echo "See web_viewer/vendor/wa-sqlite/README.md for the rebuild command." >&2
  exit 1
fi

# ReAgent is a git submodule tracked at edge; its dist/ is build output and
# the viewer consumes it via a file: dependency, so build it first.
if [ ! -f web_viewer/vendor/reagent/package.json ]; then
  echo "error: web_viewer/vendor/reagent is missing — run: git submodule update --init" >&2
  exit 1
fi

echo "==> building reagent (submodule)"
pnpm --dir web_viewer/vendor/reagent install --frozen-lockfile
pnpm --dir web_viewer/vendor/reagent build

echo "==> installing web_viewer deps"
pnpm --dir web_viewer install --frozen-lockfile

echo "==> building web viewer (static SPA, base /atrain/app/)"
pnpm --dir web_viewer build

echo "==> staging website/app"
rm -rf "$OUT"
mkdir -p "$OUT"
cp -R web_viewer/dist/client/. "$OUT"/
# The SPA build (no SSR, no prerendered routes) emits its shell as
# _shell.html; serve it as index.html so Pages picks it up.
if [ ! -f "$OUT/index.html" ] && [ -f "$OUT/_shell.html" ]; then
  cp "$OUT/_shell.html" "$OUT/index.html"
fi

# GitHub Pages has no server-side rewrites: deep links such as
# /atrain/app/r/owner/repo/sessions/<id> 404, and Pages then serves 404.html.
# Copying index.html there lets the router take over the URL client-side.
cp "$OUT/index.html" "$OUT/404.html"

echo "==> staged:"
du -sh "$OUT"
find "$OUT" -maxdepth 1 -type f | sort

echo "Done — website/app/ is generated; do not commit it."