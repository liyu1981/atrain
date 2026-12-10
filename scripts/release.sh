#!/usr/bin/env bash
# Release packaging helper (Phase 7, P7-5).
# Builds the release binary and emits SHA-256 checksums for distribution.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_NAME="atrain"
OUT_DIR="$REPO_ROOT/target/release"

echo "==> Building release binary ($BIN_NAME)"
cargo build --release --bin "$BIN_NAME" --manifest-path "$REPO_ROOT/Cargo.toml"

BIN="$OUT_DIR/$BIN_NAME"
if [[ ! -x "$BIN" ]]; then
  echo "error: release binary not found at $BIN" >&2
  exit 1
fi

VERSION="$("$BIN" --version 2>/dev/null | awk '{print $2}' || echo "unknown")"
echo "==> Version: ${VERSION:=unknown}"

SUM_FILE="$OUT_DIR/${BIN_NAME}-${VERSION}-sha256.txt"
sha256sum "$BIN" | awk '{print $1, "'"$BIN_NAME"'"}' > "$SUM_FILE"

echo "==> Checksums written to $SUM_FILE"
cat "$SUM_FILE"
echo "==> Binary: $BIN ($(stat -c %s "$BIN") bytes)"
