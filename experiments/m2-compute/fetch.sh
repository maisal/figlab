#!/bin/sh
# Prepare just the A2 solver for the S6 path dependency. No C compiler needed.
set -eu
cd "$(dirname "$0")"
mkdir -p downloads ../s6-fit/downloads
if [ ! -f downloads/lm.crate ]; then
    curl -fsSL -m 120 -A figlab-compute-experiment -o downloads/lm.crate.tmp \
        https://static.crates.io/crates/levenberg-marquardt/levenberg-marquardt-0.15.0.crate
    mv downloads/lm.crate.tmp downloads/lm.crate
fi
echo "8be7a65739a815308eef33a6d8c78e435a7317305d5b0af0c8c465a2d7ac6fc6  downloads/lm.crate" | shasum -a 256 -c -
dir=$(mktemp -d downloads/solver.XXXXXXXX)
trap 'rm -rf "$dir"' EXIT
tar -xzf downloads/lm.crate -C "$dir" --strip-components=1
cp ../s6-fit/patches/lm-bounded.Cargo.toml "$dir/Cargo.toml"
patch -s -p1 -d "$dir" < ../s6-fit/patches/lm-bounded.patch
dest=../s6-fit/downloads/lm-bounded
if [ -d "$dest" ]; then
    # Check an existing S6 build without overwriting it.
    diff -r "$dir/src" "$dest/src"
    cmp "$dir/Cargo.toml" "$dest/Cargo.toml"
    cmp "$dir/build.rs" "$dest/build.rs"
else
    mv "$dir" "$dest"
fi
