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

# The viewer is a client-routed SPA: the only real paths are `/` and `/r`
# (everything else — repo, ref, tab, open session, filters, paging — rides as
# query params, see web_viewer/src/routes/r.tsx). GitHub Pages has no
# server-side rewrites, but it resolves an extensionless URL to a sibling
# `.html` file with no redirect, so a copied shell at `r.html` makes
# /atrain/app/r?repo=...&ref=HEAD load the app directly (HTTP 200, URL and
# query untouched).
cp "$OUT/index.html" "$OUT/r.html"

# Hosts that DO serve a per-directory 404.html (Pages serves the site-wide
# root one, which is the docs 404) get the shell for unknown /app/* paths so
# the router can take over. Harmless elsewhere.
cp "$OUT/index.html" "$OUT/404.html"

echo "==> staged:"
du -sh "$OUT"
find "$OUT" -maxdepth 1 -type f | sort

echo "Done — website/app/ is generated; do not commit it."