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
