#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --locked --offline
cargo test --locked --offline --all-features
python3 -B -m unittest discover -s poc -p test_webdav_control.py
node --test poc/*/*.test.mjs adapters/azminecraft/*.test.mjs
rustc --edition=2024 --test poc/07-dart/jobs.rs -o target/job-test
target/job-test
rustc --edition=2024 --crate-type=cdylib poc/07-dart/jobs.rs -o target/libjobs.dylib
if command -v dart >/dev/null; then dart poc/07-dart/check.dart; else echo "SKIP Dart SDK unavailable"; fi
sh poc/06-runner/run.sh --pkg
if rustup target list --installed | grep -qx wasm32-unknown-unknown; then
  sh poc/06-runner/run.sh --wasm
else
  echo "SKIP wasm32-unknown-unknown unavailable"
fi
