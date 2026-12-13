#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
bash ../../tools/fetch_embedded_textures.sh
rustup target add wasm32-wasip3
cargo build --release --locked --target wasm32-wasip3 --target-dir target
mkdir -p ../../dist
install -m 0644 target/wasm32-wasip3/release/minedmap_pumpkin.wasm ../../dist/minedmap-pumpkin.wasm
sha256sum ../../dist/minedmap-pumpkin.wasm
