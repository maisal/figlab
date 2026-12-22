# Fit verification

Run `mise run numeric`. It also runs as part of `mise run check:web` in CI.
Only the test programs link the [27 public domain NIST StRD files](data/README.md),
their reader and the model formulas adapted from S6.
They call the same figlab-core solver as Quick Fit.

Use both NIST starting points with analytic derivatives and forward differences.
Allow 1,000 Jacobian evaluations for these tests. The default for Quick Fit is 200.
Check convergence and at least five significant digits for every parameter.
Require four digits for the standard errors and residual sum of squares.
Use the negative base-ten logarithm of the relative error. Check two exceptions.

- BoxBOD from start 1 reaches the known local minimum. Check the residual sum of squares near 9771.5. Start 2 must reach the certified solution.
- Lanczos1 has a residual sum of squares around 1.4e-25. Require two digits for the errors and residual sum. Keep the same five-digit target for the parameters.

Also test a weighted line with a fixed intercept and a slope at its upper limit.

Compare all result bytes from release Rust and the optimized compute profile for wasm.
Include parameters, errors, covariance, chi-square, reduced chi-square, sample and iteration counts,
convergence, curves and residuals. The binary format keeps each floating-point bit.

The last case uses 100,000 equally spaced points from 0 to 10.
Add `0.1*sin(173*x)` to a Gaussian with parameters `[1, 5, 4.7, 0.8]`.
Start at `[0.5, 3, 5.2, 1.2]`. Time seven more wasm calls after checking the first result.
Report the median including data generation, fit, covariance and copying the results to Node.
Browser interaction and automatic initial estimates are measured separately.
