# Checking the built-in names for v0.2

The [command table](../spec/commands.json) is the source for names and signatures.
The [runner](../crates/figlab-runner/src/prepare.rs) accepts `help` and a
subset of `source`, `load`, `graph`, `plot` and `export`.
Quick Plot also calls the core directly for histograms, category counts and fits.

Run `mise run check:lang` to validate the table and its examples against the
schema. Run `cargo test --locked -p figlab-lang` to parse examples and check
[function signatures and model expressions](../crates/figlab-lang/tests/catalog.rs).
Run `cargo test --locked -p figlab-core` for the model and aggregation tests.

## Looking up a topic

Run `figlab help` to list commands, built-in functions and fit models.
Look up a name with `figlab help fit`, `figlab help ramp` or `figlab help gauss`.
In a script, `help` and `help gauss` write the same text to standard output.
Names are case-sensitive. An unknown topic gives E3001 at the topic name.
Execution stops there, even if the script has more statements.

Use `figlab help gauss --json` to get the complete `gauss` object from the table.
Use `figlab help --json` for the array of all entries in table order.
Errors go to standard error. An unknown topic exits with status 1.
An invalid command line exits with status 2.

In **Quick Fit**, select a model and open **Model details**. Compare the
typeset formula with the expression you can copy into a script.
Parameter units use the units of x and y. For example, a Gaussian peak
measured in counts against energy in meV has width in meV and area in
counts times meV.

The CLI and the public reference show only built-ins. Neither searches
for function files. A project host can add help to its own session with
[`Catalog::add_functions`](../crates/figlab-lang/src/help.rs). It takes a
parsed `.figf` file and keeps the signatures and adjacent
[`///` comments](language.md#61-documentation-comments).
The catalog adds all the signatures together or rejects the file. It reports
E3009 for an unknown argument in a comment and E3010 for a repeated one.
To check the bodies and obtain a catalog for all files together, use the
[function checker](checker.md#pure-functions).

## Names in a project

A new function or model name can break a saved `.figf` file once user functions
ship in v0.2. A user function with that name gets E3013. An array can still
have the same name. For example, `sum` can be an array in `sum(sum)`.
See [name resolution](language.md#7-name-resolution).

| Use | Functions | What to check |
| --- | --- | --- |
| Element by element | `exp`, `ln`, `sqrt`, `sin`, `round`, `trunc`, `voigtpeak` | `ln` uses the natural logarithm. The two widths of `voigtpeak` are scalars. |
| Reduction | `sum`, `max` | Skip NaNs. Add in index order. |
| Construction | `ramp`, `zeros`, `fill`, `repeat` | Only the point count is positional in `ramp`. Its start and step default to 0 and 1. |
| Coordinates | `values`, `xvalues`, `yvalues`, `index` | `values` removes coordinates. `yvalues` needs at least two dimensions. |
| Aggregation | `histogram`, `count` | `bins` is required by name. Counts keep strings in order of first appearance. |
| Conversion | `str`, `num` | Conversion between text and numbers is explicit. |
| Project objects | `nameof`, `folders`, `arrays` | The last two return collections in name order. Loop execution starts in v1. |

The [schema](../spec/schema/commands.schema.json) allows one to four dimensions.
`yvalues` needs a second axis. Of the arrays planned for v0.2, only 2D arrays qualify.

The [category axis specification](spec.md#831-category-axes) puts
`groupmean` and `groupstd` in v1. They have no entry in the v0.2 table.
The language calls the natural logarithm `ln`. Its name in the
[Rust math module](../crates/figlab-core/src/math.rs) is `log`.

## Fits

Each model's `guess` explains how it estimates starting values. See
[automatic starts](fit-models.md) for sample selection, bounds and fallbacks.
Compare the formulas with the [models](../crates/figlab-core/src/fit/models.rs)
when running these cases through the interpreter.

- Use a different value for each coefficient of `line` and `poly2` through
  `poly9` to catch a change in coefficient order.
- Check `fwhm` and `area` for both `gauss` and `lor`. These are derived
  quantities. They do not add names to the function table.
- For `voigt`, test each width at zero with the other width positive.
  The two individual bounds allow zero, but both widths cannot be zero together.
- Use nonzero time constants for `expdecay` and `dblexp` and a nonzero width
  for `sigmoid`. At zero the core returns NaN.
- Try a fractional exponent for `power`. Check the phase of `sine` in radians.
  Use positive x and center for `lognormal`.

The [core tests](../crates/figlab-core/src/fit/models/tests.rs) compare model
metadata with the table and check numerical results against independent values.
Those tests do not execute the formula text. Compare the evaluated `body` with
`Builtin::value` and each `derived` expression with `Builtin::derived` once
the interpreter can run them.
