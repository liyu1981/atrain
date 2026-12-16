#!/usr/bin/env bash
# atrain one-line installer (Unix-like):
#
#   curl -fsSL https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.sh | bash
#
# Downloads the latest GitHub release binary for this platform (override the
# version with ATRAIN_VERSION=vX.Y.Z, the install dir with ATRAIN_BIN_DIR).
set -euo pipefail

REPO="liyu1981/atrain"
BIN_DIR="${ATRAIN_BIN_DIR:-$HOME/.local/bin}"
VERSION="${ATRAIN_VERSION:-}"

os=$(uname -s | tr '[:upper:]' '[:lower:]')
arch=$(uname -m)
case "$os-$arch" in
  linux-x86_64) TRIPLE=x86_64-unknown-linux-gnu ;;
  linux-aarch64) TRIPLE=aarch64-unknown-linux-gnu ;;
  darwin-arm64) TRIPLE=aarch64-apple-darwin ;;
  *)
    echo "atrain: unsupported platform $os-$arch; see https://github.com/$REPO/releases" >&2
    exit 1
    ;;
esac

if [ -z "$VERSION" ]; then
  VERSION=$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" |
    grep -m1 '"tag_name"' | sed -E 's/.*"tag_name": *"([^"]+)".*/\1/')
fi
VERSION="${VERSION#v}"

pkg="atrain-$VERSION-$TRIPLE"
url="https://github.com/$REPO/releases/download/v$VERSION/$pkg.tar.gz"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "atrain: downloading $url"
curl -fsSL -o "$tmp/$pkg.tar.gz" "$url"
curl -fsSL -o "$tmp/$pkg.tar.gz.sha256" "$url.sha256"
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$tmp" && sha256sum -c "$pkg.tar.gz.sha256" >/dev/null)
elif command -v shasum >/dev/null 2>&1; then
  (cd "$tmp" && shasum -a 256 -c "$pkg.tar.gz.sha256" >/dev/null)
else
  echo "atrain: warning: no sha256 tool found, skipping checksum" >&2
fi
tar -xzf "$tmp/$pkg.tar.gz" -C "$tmp" --strip-components 1

mkdir -p "$BIN_DIR"
cp "$tmp/atrain" "$BIN_DIR/atrain"
chmod 755 "$BIN_DIR/atrain"
echo "atrain: installed $BIN_DIR/atrain"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "atrain: note: $BIN_DIR is not on your PATH; add it to run 'atrain' directly." ;;
esac