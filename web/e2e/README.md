# Check Quick Plot

Run `mise run dev` and drop `tests/import/utf8_bom.csv` on the page.
You can also use **Choose file**. Check the time and signal labels, then use
**Save SVG**. The download is `fig1.svg`. Use **Open file** or drop a new file
to replace the plot. An import error leaves the previous plot in place.

For a repeatable test, run `BROWSER_CHANNEL=chrome mise run e2e` with Chrome
installed. To use the bundled Chromium build instead, run
`mise run install:web`, `pnpm exec playwright install chromium` and
`mise run e2e`. Use `BROWSER_NAME=firefox` or `BROWSER_NAME=webkit` with
the matching Playwright browser installed.

The test starts Vite preview on the local machine. It drops an invalid file
and then the shared CSV. It checks the canvas, reuse of Arimo glyph paths
and both downloads across a resize. It then opens a mixed TSV, checks two line colors,
zooms with the wheel and a box, pans with Space and resets the range.
It compares closest and unified readings, pins them and copies their values into a test clipboard.
It hides and isolates lines, changes the Y scale and checks the unchanged SVG.
It changes both axes and tests recovery from a rejected column selection.
It also checks the read-only table, index navigation and SVG output after closing it.
Set `FIGLAB_MULTI_SCREENSHOT` to a PNG path to capture the multi-line plot.
Use `FIGLAB_TABLE_SCREENSHOT` to capture the table. Set `FIGLAB_REFERENCE` to the
[CLI output](../../tests/lang/m2/README.md) to compare both paths byte for byte.
Set `FIGLAB_OUTPUT` and `FIGLAB_RESIZED_OUTPUT` to two different file paths
to keep both downloads even if the comparison fails. To check a running site, set
`FIGLAB_URL` to its root URL with a trailing slash and run
`node web/e2e/plot.mjs` from the repository root.

For files over 1 MiB, the test observes a preview on the canvas before the
worker starts the full read. It then checks that a malformed last row
leaves the previous SVG unchanged. Run `node tools/check-worker.mjs` after
the production build to check cancellation and the general reader fallback.

The import dialog test corrects a missing marker and column names in a rejected file. It checks a failed reimport and a cancelled edit against the previous SVG. It also sets every option on a narrow screen, reopens the dialog and checks the comment and missing value switches.

The time-axis check compares calendar labels with elapsed seconds, switches
columns, resizes the graph, and exports a series that crosses midnight.

The bar test opens `tests/figures/fig05-grouped-bars/data/hardness.csv`.
It checks labels, category order, hover and the fixed category range.
For grouped bars, stacked bars, category counts and a histogram, it reads
the bar centers and colors from SVG and compares them with canvas pixels.
It checks both export choices for a hidden series on log Y and a zoomed histogram.
Set `FIGLAB_BARS_SCREENSHOT` to save the grouped bars.

The Quick Fit test builds a 401-point Gaussian with a known center.
It checks the fitted curve, errors and units, TSV copy, F-drag selection,
edge adjustment, weights, invalid starts, preview, retry and series changes.
Set `FIGLAB_FIT_SCREENSHOT` to capture the selected range and fitted values.

## Measure Quick Plot

Run the [benchmark](bench.mjs) from the repository root with Chrome installed.

```sh
mise run check:web
BROWSER_CHANNEL=chrome mise exec node -- node web/e2e/bench.mjs
```

For Playwright's bundled Chromium, run `pnpm exec playwright install chromium`
and omit `BROWSER_CHANNEL`. The script serves the production build on localhost.
It writes the browser channel and individual times in milliseconds to `target/bench.json`.
[bench.yml](../../.github/workflows/bench.yml) runs on pushes to main and on
manual requests. Each run adds a table to the job summary and keeps the JSON
for 30 days. Compare runs on similar hardware and browser versions. Hosted
runner load varies, so the workflow has no speed thresholds. The script stops
with an error if a requested drawing does not finish within 90 seconds.

Each case opens a new page at 1440 × 920 CSS pixels with device scale 1.
The page generates a CSV with 100,000 or 10 million rows (over 100 MB for
the larger file). Both files have an ascending index and two repeating
staircase signals. File generation and page startup finish before the drop.

- For the single drop, **first** marks the first glyph drawn after the preview
  lines. **Exact** marks the full plot.
- Repeat each interaction seven times, waiting for the last plot to finish
  before the next action. Start at wheel input, release of a zoom box, one
  pointer move during a Space drag, a reset double-click or a click.
  **Hide** and **show** use the legend. **Remove** and **add** use the Y checkbox.
- **First** marks the first update of the main canvas after input. It can
  use a transformed image. **Exact** marks the update after the matching
  compute worker reply. Both use the browser clock when the app finishes
  issuing Canvas commands. They exclude physical display latency.

This covers part of [the speed targets](../../docs/spec.md#13-non-functional-requirements).
It does not measure continuous frame rates, data with many gaps or Quick Fit.
