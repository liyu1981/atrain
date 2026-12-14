#!/usr/bin/env bash
# Build crates/atrain-wasm for wasm32 and generate JS bindings into
# src/wasm/pkg (git-tracked: it is the artifact Vite bundles and Pages serves).
set -euo pipefail
cd "$(dirname "$0")/../.."

cargo build -p atrain-wasm --target wasm32-unknown-unknown --release
wasm-bindgen \
  --target web \
  --out-dir web_viewer/src/wasm/pkg \
  --out-name atrain_wasm \
  target/wasm32-unknown-unknown/release/atrain_wasm.wasm
