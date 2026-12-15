#!/usr/bin/env bash
# Stage the web viewer as a static SPA inside the marketing site so GitHub
# Pages serves it at /atrain/app/ (site root /atrain/ + app/ in the artifact).
#
# Output: website/app/ (generated — gitignored). Deployed by .github/workflows/pages.yml.
set -euo pipefail
cd "$(dirname "$0")/../.."

REPO_ROOT="$PWD"
OUT="$REPO_ROOT/website/app"

echo "==> installing web_viewer deps"
pnpm --dir web_viewer install --frozen-lockfile

echo "==> building web viewer (static SPA, base /atrain/app/)"
pnpm --dir web_viewer build

echo "==> staging website/app"
rm -rf "$OUT"
mkdir -p "$OUT"
cp -R web_viewer/dist/client/. "$OUT"/

# GitHub Pages has no server-side rewrites: deep links such as
# /atrain/app/r/owner/repo/sessions/<id> 404, and Pages then serves 404.html.
# Copying index.html there lets the router take over the URL client-side.
cp "$OUT/index.html" "$OUT/404.html"

echo "==> staged:"
du -sh "$OUT"
find "$OUT" -maxdepth 1 -type f | sort

echo "Done — website/app/ is generated; do not commit it."