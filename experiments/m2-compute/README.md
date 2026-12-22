# M2 compute wasm benchmark

Does Rust opt-level 3 save enough time in the compute worker to justify
a larger download? [ADR 0017](../../docs/adr/0017-compute-wasm-optimization.md)
records the choice.

## Reproduce

From the repository root, with the tools from `mise.toml`, curl, shasum, tar and patch installed, run

```sh
mise exec -- sh experiments/m2-compute/run.sh
```

The first run downloads the MIT-licensed `levenberg-marquardt` 0.15.0
crate and checks its SHA-256. It prepares the [S6 bounds patch](../s6-fit/patches/lm-bounded.patch)
in `experiments/s6-fit/downloads/lm-bounded` or checks the copy already there.
[S6](../s6-fit/README.md) also explains the origin of the solver.
This experiment has its own Cargo workspace and lock file. It uses the S6
Rust code without the C candidate. No solver source or generated data is shipped.

The script builds two wasm modules twice each.

- `bench` combines the fit and the production line selector in one compute
  module with a small benchmark interface. This is the module timed below.
- `compute` is the product package `figlab-wasm-compute`. At the time of
  the measurement it exported only its package name. Its size is a baseline
  for the build pipeline. It will grow as the worker gains commands.

Both builds use the `wasm` profile for `wasm32-unknown-unknown`.
Only `CARGO_PROFILE_WASM_OPT_LEVEL` changes, from `z` to `3`.
Both keep LTO, one codegen unit and abort on panic. Both go through
`wasm-bindgen --target web` and `wasm-opt -Oz` with the [production flags](../../mise-tasks/wasm).
Output goes to `pkg/z/` and `pkg/3/`. To repeat the timings without
rebuilding, run `mise exec -- node experiments/m2-compute/time.mjs`.

## Workloads

- **Fit.** Use S6's `gauss_data` and `gauss_spec` for 100,000 points,
  with x equally spaced from 0 to 10 inclusive. The model is
  `y0 + a * exp(-((x - x0) / w)^2)`. True parameters are
  `[1, 5, 4.7, 0.8]`. Add normal noise with standard deviation 0.1
  (S6 SplitMix64 seed 7 and Box–Muller). Start at `[0.5, 3, 5.2, 1.2]`
  with all parameters free and unit weights. Use the A2 solver from
  [ADR 0015](../../docs/adr/0015-fitting-library.md), analytic derivatives,
  tolerance 30 machine epsilons and at most 200 Jacobians. Include the
  final Jacobian and QR for standard errors and covariance.
- **Line.** Use [`LineTrace::select`](../../crates/figlab-core/src/line.rs)
  with 3,200 device columns and 10,000,000 samples. For index i from
  0 to 9,999,999, x = i and y = `sin(0.001*i) + 0.05*sin(0.37*i)`.
  Set y to NaN at multiples of 100,003 and to 5 at other multiples of
  17,011. This tests gaps and narrow peaks. Measure three operations
  from [ADR 0011](../../docs/adr/0011-drawing-large-traces.md).
  Rebuild drops the previous pyramid, builds a fresh one and selects
  the full trace. Full reuses the pyramid at the same limits.
  Zoom reuses it for x from 4,950,000 to 5,049,999 inclusive (1%).

## Measurement

Measured on 2026-12-22 on Apple M1 Max, 64 GiB, macOS 27.3 arm64.
Rust and Cargo 1.99.0, LLVM 23.1.1, wasm-bindgen crate and CLI 0.2.129,
Binaryen 133, nalgebra 0.34.2, libm 0.2.16. Node 24.14.1 ran the wasm
in V8 13.6.233.17-node.44. These timings exclude the browser UI,
worker messaging and rendering.

Before timing, the script requires both builds to return identical bytes.
It compares the following arrays and checks each timed result against
the same bytes after stopping the clock.

- 29 f64 values from the converged fit. These cover the four parameters,
  four standard errors, 16 covariance entries, residual sum of squares,
  degrees of freedom, iterations and counts of residual and Jacobian
  evaluations. Both gave parameters `[0.9994779692670029, 5.0011871660710945,
  4.69994019695404, 0.800024660177005]`, RSS 1002.1486358662439,
  99,996 degrees of freedom and eight iterations.
- All xy pairs, including NaN break markers. Both gave 12,886 pairs
  for rebuild and full, and 11,957 for zoom.

Use one instance per level. The clock covers the JS call, wasm work and
return copy to a Float64Array. Instantiation, data generation and the
initial ascending-x check happen once outside the timings.
Each case has six warm-up calls and 30 timed calls per build.
Alternate which level runs first in each pair. Use `performance.now()`
and report the median and nearest-rank p95 in ms.

| Workload | z median | 3 median | z p95 | 3 p95 |
|---|---:|---:|---:|---:|
| Gaussian fit and errors | 110.49 | 70.22 | 115.49 | 74.67 |
| Rebuild and select | 33.43 | 33.55 | 34.49 | 33.98 |
| Full | 2.97 | 2.55 | 3.22 | 3.13 |
| Zoom | 0.627 | 0.622 | 0.718 | 0.664 |

An earlier run gave median fit times of 118.28 and 74.51 ms, rebuild
times of 36.06 and 36.15 ms, full times of 3.27 and 3.16 ms and zoom
times of 0.630 and 0.635 ms. Small differences in decimation vary with load.

Sizes in bytes after wasm-opt, excluding the JavaScript loaders. Compression
uses Node's `gzipSync` at level 9, as in the budget in ADR 0013.

| Module | z raw | 3 raw | z gzip | 3 gzip |
|---|---:|---:|---:|---:|
| Fit and line benchmark | 82,956 | 107,463 | 36,763 | 44,065 |
| Product compute boundary | 12,295 | 13,119 | 5,570 | 5,780 |

The production `mise run wasm` build gave the same compute bytes as the
level 3 product build here. To check this after a build, run
`cmp web/wasm/compute_bg.wasm experiments/m2-compute/pkg/3/compute_bg.wasm`.
