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
It also checks the table, index navigation and SVG output after closing it.
The project test runs [table edits](table.mjs) in Chrome. It checks a 2D array with
coordinates, a rejected change to the time origin, two overlapping pastes, a new
column and the saved history. It uses clipboard events with synthetic data.
It saves an image of the selection in `target/screenshots/table.png`.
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

The Help test opens the panel with the keyboard, checks search, focus and
scrolling, and closes it with Escape. It also opens a topic at 375 pixels.
The reference check opens the separate page linked from Quick Plot.
It checks the topic links against the catalog, looks up a model by keyboard,
and follows a direct link at a narrow viewport.

## Measure Quick Plot

Run the [benchmark](bench.mjs) from the repository root with Chrome installed.

```sh
mise run check:web
BROWSER_CHANNEL=chrome mise exec node -- node web/e2e/bench.mjs
```

For Playwright's bundled Chromium, run `pnpm exec playwright install chromium`
and omit `BROWSER_CHANNEL`. The script serves the production build on localhost.
It writes the individual timings in milliseconds and memory measurements in
bytes to `target/bench.json`. The report includes the browser version and
channel, OS, CPU, host memory and viewport. CI also records the commit.
[bench.yml](../../.github/workflows/bench.yml) runs on pushes to main and on
manual requests. Each run adds a table to the job summary and keeps the JSON
for 30 days. Compare runs on similar hardware and browser versions. Hosted
runner load varies, so the workflow has no speed thresholds. The script stops
with an error if a requested drawing does not finish within 90 seconds.

Each case opens a new page at 1440 × 920 CSS pixels with device scale 1.
All files use synthetic data. File generation and page startup finish before
the drop. Use the page clock for both ends of each timing. These measurements
exclude physical display latency.

### Staircase signals

The two `steps` cases use 100,000 and 10 million rows (over 100 MB for the
larger file). For row `i` starting at zero, plot `1 + floor(i / 1000) % 97` and
`1 + floor(i / 2000) % 43` against `i`.

- For the single drop, **first** marks the first glyph drawn after the preview
  lines. **Exact** marks the full plot.
- Repeat each interaction seven times, waiting for the last plot to finish
  before the next action. Start at wheel input, release of a zoom box, one
  pointer move during a Space drag, a reset double-click or a click.
  **Hide** and **show** use the legend. **Remove** and **add** use the Y checkbox.
- **First** marks the first update of the main canvas after input. It can
  use a transformed image. **Exact** marks the update after the matching
  compute worker reply. Both end when the app finishes issuing Canvas commands.
- **Closest** and **unified** start at a pointer move to an original sample
  absent from the screen points. Use seven locations on the first series.
  **First** marks the worker reply. **Exact** marks the DOM update that shows
  the expected point index in each reading. Check the returned indices and
  values against the file. **Worker** is the round trip from posting the
  search to receiving its reply.

### Quick Fit

The `peak` case uses 100,000 rows with one Y column. For row `i` starting
at zero use `x = i`, `t = (x - 50000) / 13000` and
`y = 200 + round(5000 * exp(-t*t)) + i % 7 - 3`.
This smaller file skips the import preview. Both drop timings refer to the
full plot.

Select **gauss** in Quick Fit. Keep the full range, automatic initial
values and no weights. Check that the fit converged, used all rows, returned
a curve and recovered the center within one sample. Measure from the model
change to the parameter table in the DOM (**first**) and to the canvas draw
after the fit reply (**exact**). Both include panel dispatch.
The delay for repeated range changes does not apply to a model change.
**Worker** is the fit request round trip alone. Select **Off** and
wait for the plot to redraw before repeating. All seven runs are recorded
in order, including the first fit.

### Memory

The script pauses the compute wasm download once per page to observe the
worker's memory. This adds a local Playwright round trip to the drop.
Read the wasm buffer's byte length after the full plot and again at the end
of the case. Wasm memory can grow and reuse pages. These numbers measure
capacity, including free space. Also report the largest single point buffer
sent to the page. The measurements exclude the JS heap, file storage, render
wasm and the sum of all buffers in flight.

This covers part of [the speed targets](../../docs/spec.md#13-non-functional-requirements).
Continuous frame rates and data with many gaps still need separate checks.

## Check the command editor

Run `node web/e2e/editor.mjs` after building the app. The test uses Chrome
and replaces the folder picker with private directory handles.
It tests completion, hover, diagnostics, command entry, script ranges,
history, function replacement, reopening and the first plot from a script.
It checks source picker errors, reconnecting a source to another folder
and updating Quick Plot columns after an edit.
It saves the result to `target/screenshots/editor.png`.
