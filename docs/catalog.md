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

`figlab help` and the public reference show only built-ins. In a script,
`help` also lists [saved project functions](functions.md). Use `help linbg`
to see the signature and adjacent [`///` comments](language.md#61-documentation-comments)
for a project function called `linbg`. The [function checker](checker.md#pure-functions)
reports E3009 for an unknown argument in a comment and E3010 for a repeated one.

The **Help** panel has a **User functions** group when the app supplies
the current project's functions. Search for a name or a phrase from a
comment. Press Enter or choose a name to read its signature and comments.
The panel displays comments as plain text. It keeps these topics out of
links, the page title and the public reference.

[Completion and hover details](../web/src/reference.tsx) use the entry
from the language worker. Model details use the same view as Quick Fit
and the public reference. The editor will show these details when it
connects to the language worker.

## Names in a project

A new built-in function or model name can break a saved `.figf` file.
A user function with that name gets E3013. An array can still
have the same name. For example, `sum` can be an array in `sum(sum)`.
See [name resolution](language.md#7-name-resolution).

| Use | Functions | What to check |
| --- | --- | --- |
| Element by element | `exp`, `ln`, `sqrt`, `sin`, `round`, `trunc`, `voigtpeak` | `ln` uses the natural logarithm. The two widths of `voigtpeak` are scalars. |
| Reduction | `sum`, `max` | Skip NaNs. Add in index order. |
| Construction | `ramp`, `zeros`, `fill`, `repeat` | Only the point count is positional in `ramp`. Its start and step default to 0 and 1. |
| Coordinates | `values`, `xvalues`, `yvalues`, `index` | `values` removes coordinates. `yvalues` needs at least two dimensions. |
| Aggregation | `histogram`, `count` | `bins` is required by name. Counts keep strings in order of first appearance. |
| Conversion | `str`, `num`, `textcells` | Conversion between text and numbers is explicit. Only `textcells` decodes pasted text escapes. |
| Project objects | `nameof`, `folders`, `arrays` | The last two return collections in name order. Loop execution starts in v1. |

The [schema](../spec/schema/commands.schema.json) allows one to four dimensions.
`yvalues` needs a second axis. Of the arrays planned for v0.2, only 2D arrays qualify.

The [category axis specification](spec.md#831-category-axes) puts
`groupmean` and `groupstd` in v1. They have no entry in the v0.2 table.
The language calls the natural logarithm `ln`. Its name in the
[Rust math module](../crates/figlab-core/src/math.rs) is `log`.

## Running built-in functions

The [runner](../crates/figlab-runner/src/builtin.rs) uses the argument
names, types, dimensions and defaults generated from the table.
Missing, repeated or unexpected arguments give E4010 at the function name.
The runner checks these rules before evaluating any argument.
An argument of the wrong type gives E4004 at its expression.

```
array grid = repeat(ramp(3, step=0.5, unit="s"), 2)
array offset = xvalues(grid) - index(grid)
let peak = max(offset)
let label = "peak " + str(peak)
```

`ramp` uses its unit for both samples and coordinates.
`repeat` keeps the storage type, unit and x axis. The y axis starts unset.
`index` starts at zero on every row. `xvalues` and `yvalues` need set
coordinates on that axis. They return samples in the axis unit.
`values` removes all coordinates and keeps the storage type and data unit.
It shares the input samples. Repeated calls on a stored array do not
reserve another sample buffer. A temporary array still counts until
the last operation that reads it finishes.
For the same shape, these operations share immutable metadata and buffers
where possible.

`sum` and `max` skip missing samples. An empty or all-missing input gives
zero for `sum` and NaN for `max`. For matrices the x index advances first.
`histogram` and `count` use the same [rules as Quick Plot](spec.md#831-category-axes).
The caller supplies the remaining allocation budget. Category labels count
toward that budget along with samples and coordinate units. A result or
temporary buffer beyond the budget gives E5011.

`textcells(["\N", "", "a\nb", "\\n"])` gives one missing string, one empty
string, two lines in one cell and a literal backslash followed by n.
See [the replay rules](replay.md#pasting-text).

`str` uses the [formatter's numeric spelling](format.md), including
signed zero. `num` reads one number with an optional sign, including
`nan` and `inf`. It rejects units, extra characters and overflowing
decimals with E5008.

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
The [runner tests](../crates/figlab-runner/tests/run.rs) execute the formulas
in the table. They compare each `body` with `Builtin::value` and each
`derived` expression with `Builtin::derived`.
