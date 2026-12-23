# M2 CSV to SVG

[figure.figc](figure.figc) matches the [language case](../../lang/m2/figure.figc)
byte for byte. The input is [utf8_bom.csv](../../import/utf8_bom.csv),
including its byte order mark. See [spec.md 6.7.1](../../../docs/spec.md#671-csv-to-svg-in-m2)
for the shared graph settings.

## Run the comparison

From the repository root run `mise run figures`. It builds the release CLI.
Each script gets a fresh project with one CSV under `raw/`. The command
is `figlab run tests/figures/m2/figure.figc --project <dir>` for the first
case. The test saves the resulting `fig1.svg` as `target/figures/native/figure.svg`
and compares it with [expected.svg](expected.svg) byte for byte.
On a difference the task fails and leaves a unified diff in `figure.diff`
beside the actual SVG. CI keeps the files from both jobs for seven days,
including successful runs. This lets you inspect a difference found only
when comparing platforms. The web job also keeps the Chrome and Firefox
downloads before and after resizing, with diffs for mismatches.

The second script, [gaps.figc](gaps.figc), uses
[missing_values.csv](../../import/missing_values.csv). Expect a pair of NaNs
at indices 5, 11, 17 and 23 for the empty field, `NaN`, `NA` and `-`.
The SVG has four separate paths of five samples each. The last gap ends
the line and adds no path. This case has no separate reference SVG.

## Review the reference

The reference was checked against all 20 CSV rows. In page coordinates
the plot starts at (31.17578125, 3) pt from the top left. Its interior
is 60 mm by 45 mm. The black, solid 1 pt trace joins the samples in
file order without markers. For each row, check the plotted fractions
from the left and from the top.

- Horizontal fraction is `time / 1.9`.
- Vertical fraction is `(0.05 + (1.0048 - signal) / (1.0048 + 0.0055)) / 1.1`.
  The extra space is 5% of the signal range at each end.

| Index | Time | Signal | Page x (pt) | Page y (pt) |
|---|---:|---:|---:|---:|
| 0 | 0.0 | −0.0055 | 31.1758 | 124.7609 |
| 15, peak | 1.5 | 1.0048 | 165.4485 | 8.7981 |
| 19 | 1.9 | 0.9620 | 201.2545 | 13.7107 |

The left and bottom axes are 0.75 pt wide. The ten inward ticks extend
3.5 pt past the inner edge. In Arimo Regular at 8 pt the bottom ticks
read 0.0, 0.5, 1.0 and 1.5. The left ticks read 0.0 to 1.0 in steps of
0.2. The 9 pt titles are centered. The bottom reads `time` and the left
reads `signal` from bottom to top. All twelve labels remain SVG text.

## Change the reference deliberately

Run `mise run figures` first. If a figure change is intentional, review
the candidate SVG and the diff against the data and the checks above.
Then run these commands and include the reason in the PR.

```sh
cp target/figures/native/figure.svg tests/figures/m2/expected.svg
mise run figures
```

Only the explicit copy changes the reference. The comparison never
updates it. The tests in [figures.test.mjs](../../../tools/figures.test.mjs)
change a point, a label and one bit of a numeric value in temporary data
to verify that each change fails.

## Check the other platforms

Run the native comparison above first. Then build the site, run the
production compute and render modules under Node and compare the hashes.

```sh
mise run check:web
mise exec -- node tools/figures.mjs wasm
diff -u target/figures/native/hashes.json target/figures/wasm/hashes.json
FIGLAB_REFERENCE=target/figures/native/figure.svg BROWSER_CHANNEL=chrome mise exec -- node web/e2e/plot.mjs
```

The last command needs Chrome. It drops the original file on the built
site and compares downloads before and after a resize with the CLI result.

For each case `hashes.json` has two SHA-256 values. One covers the selected
xy pairs at 1,200 dpi, including NaN pairs, as consecutive little-endian
f64 values with no header (`.f64le`). A [native example](../../../crates/figlab-runner/examples/figure_points.rs)
calls the same import and selection code as the CLI. It independently
reads the two CSV columns in order and selects points at a fixed width
of 60 mm. Update the example if the scripts change columns or plot width.
The SVG comparison runs the actual scripts. On wasm, the samples
come directly from compute before layout. The second hash covers every
byte of the SVG. Every PR and push to main compares both hashes across
native Linux x86_64, native Linux ARM64 and wasm on Node.

To compare operating systems, run `gh workflow run ci.yml --ref main`.
The manual run uses macOS ARM64 for the `figures` job. It compares the
result with Linux x86_64 and wasm from the same commit. Manual runs have
a separate queue so a wait for a Mac cannot delay a push to main.
