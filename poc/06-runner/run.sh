#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
cargo test --offline
cargo build --offline
cp target/debug/azsync-core target/
cp poc/01-native-wasm/cases.json target/
rustc --edition=2024 --crate-type=staticlib crates/azsync-core/src/lib.rs -o target/libplan.a
headers=$(node -p "require('node:path').resolve(process.execPath,'../../include/node')")
clang -Wall -Werror -I"$headers" -bundle -undefined dynamic_lookup poc/06-runner/addon.c target/libplan.a -o target/azsync.node
node poc/06-runner/check.cjs
if [ "${1:-}" = "--pkg" ]; then
  export PKG_CACHE_PATH="$PWD/target/cache"
  mkdir -p "$PKG_CACHE_PATH/v3.6"
  cached="$HOME/.pkg-cache/v3.6/fetched-v24.22.1-macos-arm64"
  if [ -f "$cached" ]; then cp "$cached" "$PKG_CACHE_PATH/v3.6/"; fi
  ../AZMinecraft/node_modules/.bin/pkg poc/06-runner/check.cjs -t node24-macos-arm64 -o target/check
  target/check
  target/check
fi
if [ "${1:-}" = "--wasm" ]; then
  rustc --edition=2024 --target wasm32-unknown-unknown --crate-type=cdylib crates/azsync-core/src/lib.rs -o target/plan.wasm
  node poc/06-runner/check.cjs --wasm
fi
