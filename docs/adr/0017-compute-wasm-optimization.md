# 0017. Build compute wasm and its dependencies at opt-level 3

- Status: Accepted
- Date: 2026-12-22

## Context

[ADR 0013](0013-wasm-size-and-startup.md) left the Rust optimization level
for compute open until M2 could measure fitting and line decimation.
The [M2 experiment](../../experiments/m2-compute/README.md) ran both
workloads in wasm under Node 24 on an Apple M1 Max.

## Options

1. Use opt-level `"z"` for all wasm. This keeps one profile and saves bytes.
2. Use opt-level 3 for compute. Keep the other wasm modules at `"z"`.

## Decision

Use option 2. Build the compute package with the `wasm-compute` profile.
It inherits `wasm` and changes only opt-level. A separate build applies
this setting to the crates that do the calculations as well as the boundary.
Keep `wasm-bindgen --target web` and `wasm-opt -Oz` for both profiles.

## Reasons

With opt-level 3 the median time for a 100,000-point Gaussian fit including
errors fell from 110.49 to 70.22 ms. This gives more room under the
200 ms target for slower machines. Building a pyramid and selecting
10 million points took about 33.5 ms with either level. A new full view
took about 3 ms and a 1% view about 0.63 ms. All numerical fit results
and all selected xy pairs matched byte for byte.

The benchmark module grew by 7,302 bytes at gzip level 9. The small
compute entry point grew by 210 bytes. The fit speedup justifies the extra
download for these workloads. The benchmark module stays outside the app.

## Consequences

Cargo builds shared dependencies once per profile. Native release keeps
opt-level 3. Render keeps `"z"`. The 500 KiB compute budget and the
1.5 MiB startup budget in ADR 0013 still apply. Measure the actual
Pages assets as the rest of the compute worker lands. The small entry
point and a two-workload module cannot predict the full download.
