#!/usr/bin/env bash
# Cargo combines features requested by all dependents. Enabling std anywhere
# in the font stack brings back platform math (ADR 0010).
set -euo pipefail

check_features() {
    cargo tree --locked --workspace --edges normal,dev --prefix none --format '{p} {f}' "$@" |
        awk '
            $1 == "harfrust" || $1 == "skrifa" || $1 == "read-fonts" {
                seen[$1] = 1
                if ($3 != "libm") {
                    print "expected libm only for " $1 ", got: " $0
                    bad = 1
                }
            }
            END {
                if (!seen["harfrust"] || !seen["skrifa"] || !seen["read-fonts"]) {
                    print "missing dependency in the font stack"
                    bad = 1
                }
                exit bad
            }
        '
}

check_features
check_features --target wasm32-unknown-unknown
