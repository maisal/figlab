# Starting a built-in fit

The [command table](../spec/commands.json) gives each model's formula, parameter order, constraints and units.
The [fit specification](spec.md#65-curve-fitting) describes the results.

## Running a fit command

The shared runner accepts built-in models and named one-dimensional arrays.
Give X with `vs` or set coordinates on Y. For a date-time X, zero is the first
valid timestamp in the full column. The [time fixture](../tests/lang/fit/time.figc)
checks that the stored timestamps stay unchanged.

The [line fit fixture](../tests/lang/fit/line.figc) uses a closed X interval.
Both `range` and `points` include their endpoints. If both are given, a row must
meet both limits. Only finite pairs enter the fit. Each included row must have
a positive finite standard deviation when `sigma` is given.

Use a record such as `init=(a=1, b=2)` to override estimates by parameter name.
Use a list such as `fix=[a]` to hold parameters at their starting values.
Bounds such as `bounds=(b=0..10)` apply even to fixed parameters.
A fit that reaches `maxiter` without converging still saves the result
and reports a warning.
The summary is a comment in the log.

The runner builds all results before writing the folder named by `into`.
Use `replace=true` to replace an earlier result. The destination cannot contain
an input array. A [failed fit](../tests/lang/fit/failed.figc) leaves the old folder unchanged.
The curve covers the full input. Residuals are missing at excluded rows.
The memory check counts full input conversions and both full output arrays.
The solver only needs space for selected rows and their Jacobian.

## Showing a fit on a line graph

Use `style fig1 signal overlay="root.fit1"` to show the fit on the trace named `signal`.
Use the trace ID even when the original Y array is in a different folder.
An [overlay](replay.md#fit-overlays) samples the model at 1,025 positions across the fitted interval.
It follows the trace visibility and leaves the axis limits unchanged.
To remove the curve from the graph, run `style fig1 signal overlay=""`.

## Automatic starts

Use finite x and y samples in ascending x order. The x span must be positive and finite.
Apply the model constraints and any tighter bounds to each starting value.
An explicit start outside the allowed interval is an error.

The estimates below are starting points. The solver fits the full selection.
The small linear regressions used to estimate a starting point sample up to 257 evenly spaced rows.
They ignore weights. The fit itself uses the requested weights.

| Model | Starting point |
| --- | --- |
| `line`, `poly2` through `poly9` | Fit a straight line. Start all higher coefficients at zero. |
| `gauss`, `lor`, `voigt`, `lognormal` | Use the median of both ends together for the baseline. Use the first maximum for the center and its height above the baseline for the amplitude. Estimate widths from the half-height crossings. |
| `expdecay`, `dblexp` | Try time constants from 1/256 to 8 times the x span in powers of two. Try each distinct pair for a double decay. Fit the baseline and amplitudes for each candidate. Keep the smallest sum of squared residuals. |
| `power` | Try exponents 0.25, 0.5, 1, 1.5, 2, 3 and 4. For positive x also try −0.25, −0.5, −1, −2 and −4. Fit the baseline and prefactor as for decay. Estimating a real exponent requires nonnegative x. |
| `sine` | Estimate the frequency from crossings halfway between the extremes. Count a crossing after a swing of at least 10% of the full height on each side. If there are fewer than two crossings, try one cycle. Fit a constant, a sine and a cosine to estimate the baseline, amplitude and phase. |
| `sigmoid` | Use the two end medians as the plateaus. Estimate the midpoint from the half-height crossing and the width from the 25% and 75% crossings. Fall back to the center and one eighth of the x span. |

The peak estimate looks for a maximum. For an absorption dip, enter a negative amplitude and set the center near the minimum.
The Voigt derivative with respect to Gaussian width is zero at zero width. If a fit stops there, retry with a positive Gaussian width.

For each end use 5% of the rows rounded down, at least one and at most 256.
Interpolate crossings between neighboring samples.
For a peak, let `h` be half the distance between its half-height crossings.
With only one crossing use its distance to the peak. If no width can be measured, use a quarter of the span.
For `lognormal`, measure distances in log x. It requires positive x.

- Gaussian and log-normal width starts at `h / sqrt(ln(2))`.
- Lorentzian width starts at `h`.
- Voigt starts at 70% of the Gaussian width and 50% of the Lorentzian width.
  Either component may reach zero. Both widths cannot be zero together.

## Derivatives and errors

Each built-in model has an analytic parameter gradient.
The Voigt model integrates the Gaussian and Lorentzian convolution and its derivatives on a shifted contour.
It divides the result by the peak at the center.
The tests compare normalized values with a separate power series calculation.

Gaussian and Lorentzian fits also report full width at half maximum and area above the baseline.
Their standard errors use numerical differences of the formulas and the fitted covariance matrix.
The area error includes the covariance between amplitude and width.
