#!/bin/sh
set -eu
cd "$(dirname "$0")"
sh fetch.sh

rustc -Vv
cargo -V
wasm-bindgen --version
wasm-opt --version

# Use the production pipeline on both the workload and the real boundary.
target=wasm32-unknown-unknown
build_compute_module() {
    manifest=$1
    package=$2
    name=$3
    cargo build --manifest-path "$manifest" --locked --profile wasm --target "$target" \
        --target-dir "$PWD/target" -p "$package"
    input="target/$target/wasm/$(echo "$package" | tr - _).wasm"
    wasm-bindgen --target web --out-dir "pkg/$level" --out-name "$name" "$input"
    file="pkg/$level/${name}_bg.wasm"
    wasm-opt -Oz --strip-debug --strip-producers \
        --enable-bulk-memory --enable-bulk-memory-opt --enable-nontrapping-float-to-int \
        --enable-sign-ext --enable-mutable-globals --enable-reference-types \
        --enable-multivalue --enable-call-indirect-overlong "$file" -o "$file"
}

for level in z 3; do
    export CARGO_PROFILE_WASM_OPT_LEVEL="$level"
    build_compute_module Cargo.toml bench-compute bench
    build_compute_module ../../Cargo.toml figlab-wasm-compute compute
done
node time.mjs
