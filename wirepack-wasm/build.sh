#!/bin/sh
# Builds the WebAssembly module into pkg/wirepack.wasm.
# Needs `rustup target add wasm32-unknown-unknown`. Without the target, the standard library is
# built from source instead (-Zbuild-std; needs rust-src).
# If wasm-opt (binaryen) is available, the module is optimized (about 20% smaller and a little faster).
set -e
cd "$(dirname "$0")"
if rustup target list --installed 2>/dev/null | grep -q wasm32-unknown-unknown; then
  cargo build --release --target wasm32-unknown-unknown
else
  RUSTC_BOOTSTRAP=1 cargo build --release --target wasm32-unknown-unknown -Zbuild-std=std,panic_abort
fi
mkdir -p pkg
SRC=target/wasm32-unknown-unknown/release/wirepack_wasm.wasm
OPT=""
if command -v wasm-opt >/dev/null 2>&1; then OPT=wasm-opt;
elif [ -x ../wirepack-js/node_modules/.bin/wasm-opt ]; then OPT=../wirepack-js/node_modules/.bin/wasm-opt; fi
if [ -n "$OPT" ]; then
  $OPT -O3 --enable-bulk-memory --enable-sign-ext --enable-nontrapping-float-to-int --enable-mutable-globals "$SRC" -o pkg/wirepack.wasm
else
  cp "$SRC" pkg/wirepack.wasm
fi
ls -l pkg/wirepack.wasm
