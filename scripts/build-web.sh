#!/bin/sh
# Builds the web visualizer in web/: the processor as WebAssembly, and a copy of the examples.
# Serve it with: python3 -m http.server -d web
set -eu
cd "$(dirname "$0")/.."
cargo build --release --target wasm32-unknown-unknown -p dfdl-wasm
cp target/wasm32-unknown-unknown/release/dfdl_wasm.wasm web/dfdl.wasm
rm -rf web/examples
cp -r examples web/examples
