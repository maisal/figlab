# Quick Plot replay cases for M4

This is the recording contract and test plan for [#126](https://github.com/maisal/figlab/issues/126).
It covers the actions in the M3 browser and the M4 table edits.
[The command table](../spec/commands.json) and [language.md](language.md) define the language.
The checker validates the [replay options](language.md#recording-quick-plot-commands).
The shared runner executes expressions, [built-in fits](fit-models.md#running-a-fit-command)
and the [M2 graph commands](spec.md#671-csv-to-svg-in-m2).
The [line graph tests](../tests/lang/graphs/) also run on native and wasm.
They cover qualified column paths, named traces, colors, `unplot`, axis labels,
both date-time modes, fit overlays and committed views. The runner accepts literal option values here.
A line uses the last part of the Y path as its default ID. Replacing a trace keeps its position.
An explicit `as` value must be a valid name. Reserved words and command names give E5006.
A duplicate ID gives E3008 at the opening quote of `as` or at the Y name for a default ID.
A missing column path gives E3001 at the first missing name.
A committed view updates the saved graph in one reversible step.
The host supplies the current graph for the edit and owns its undo record.
The shared runner also handles [bars and histograms](../tests/lang/graphs/bars.figc).
The CLI and the compute worker derive bar positions from the same input columns.
The [plot bridge](../web/src/bridge.ts) queues one statement or GUI action at a time.
The compute worker prepares the data. The main thread accepts the graph edit through Rust.
A cancelled request cannot publish a fit even if its worker reply arrives later.
The [worker test](../tools/check-worker.mjs) holds replies to check both orders.

The [browser replay test](../web/e2e/project.mjs) compares the saved history with a
fresh session. It checks arrays, fit results, graph state and SVG bytes.
The test also runs the recorded file in the CLI.
The [editor](editor.md) runs one statement at a time through the same bridge.
It targets the single Quick Plot panel.
The [table test](../web/e2e/table.mjs) checks edits and copies between overlapping ranges.

## How to test a recording

1. Perform each action in a new browser project. Keep the state after each successful action
   and the bytes of each SVG, even when two exports share a name.
2. Save the project. Check that formatting `history.figc` again leaves it unchanged
   ([language.md 10.3](language.md#103-canonical-format)).
3. Run the history from an empty `root` in both the browser and the CLI with the same sources.
   Compare each result with step 1. Check array paths, types, shapes, values, missing positions,
   coordinates, units, labels, notes and fit results. Compare graph JSON, including trace order,
   style, axis settings and source paths. Compare the SVG bytes at each export.
4. Reopen the saved project. Compare the same data, graphs and history. Opening restores the
   snapshot once. It does not run the history or write the exports again.

The [contract tests](../crates/figlab-lang/tests/replay.rs) parse and format the six scripts below.
They check the options before and after formatting and reject invalid combinations.
The [text case](../tests/lang/expressions/textcells.figc) also runs on native and wasm.
The graph and file comparisons below describe the required execution results.

## When to record

Keep one ordered history for commands and accepted GUI actions ([spec.md 6.6](spec.md#66-history)).
Use the compute worker to format commands. Keep large arrays there.
Apply graph operations through Rust on the main thread. A command that changes the graph
waits for its reply before the next statement runs
([ADR 0012](adr/0012-data-transfer-between-workers.md), [ADR 0016](adr/0016-graph-operations-in-rust.md)).

Record concurrent edits in the order in which their results become visible.
Assign a sequence number on the main thread when the last required reply succeeds.
Queue the accepted operation for formatting by the compute worker in that order.
For example, if a GUI edit finishes while a typed fit is still computing, record the edit first.
Check the input versions before committing a pending result. Discard stale replies.
Test both orders with a delayed worker reply. Neither order may lose an edit.

Stage all parts of a GUI change together. A bad final column, invalid graph, cancelled import
or rejected paste leaves the old data, graph and history intact. This rule does not change
how a script stops at its first failing statement ([language.md 8](language.md#8-errors)).
Keep previews, open dialogs, table scrolling, copy, hover readings, crosshairs and selection handles
out of history. A transient view has no history entry or Undo step.

## Files and import settings

Use this synthetic `pulse.csv` for the [import example](../tests/lang/syntax/accept/m4-replay-import.figc).

```csv
x,rate,/s,rate,/s
1,2,3,4,5
2,4,6,8,-1
3,6,9,12,15
```

| Action | Recording | Check after replay |
|---|---|---|
| Drop or open a file | `source raw`, then `load "pulse.csv" from=raw names=[x, rate, col3, col4, col5] into=root.scan1`, then the chosen graph | Five arrays in file order. Both copies of each source label survive. The second value of `col5` is −1. |
| Correct settings and reimport | A second `load` with the accepted options and names, then a fresh graph selection | With `missing=["-1"]`, only the second value of `col5` becomes NaN. A failed preview adds no line. |
| Retry a rejected file as a histogram | Record the successful load and the histogram choice | Only the successful attempt appears. The first usable numeric column supplies X. |

**Source resolution.** A dropped `File` gives immediate access to that file only.
Assign the first available name in `raw`, `raw2`, `raw3`, … for each new binding.
Reuse a name only for a verified binding to the same file, including a correction.
Use the dropped file for the first read. Record the source name and base name.
On replay, `source raw` uses an existing folder grant or opens the browser folder picker.
The CLI looks in the project's `raw/` directory. Test with identical bytes and modification time.
Keep source names in `sources.json` and browser grants local. A reopened project can display
saved arrays without the source. Rerunning a load may need permission again.
On refusal or a missing file, stop with E5007 at the affected source or file and preserve saved data.
Never bind a different drop to an earlier name merely because the base names match.

In the import example the user sets every option on the second `load` by hand.
This tests a long command. Changing only the missing marker must leave the other automatic settings implicit.

**Import options.** Record the exact overrides used for the full read, including `header`,
`skip`, `sep`, `decimal`, `comment`, `encoding` and `missing`. Keep `comment=""` and `missing=[]`
distinct from omission. Keep automatic options omitted and the resolved settings in the notes.
For example, automatic comments accept both `#` and `%` in one file. Explicit `comment="#"`
would leave the second prefix in the table. An explicit header also changes which rows vote
on the column type ([spec.md 10.1](spec.md#101-automatic-detection)).

Record every final local name in `names`. Check that `2theta,Col1,fit` gives `col1_2,Col1,col3`.
A direct load of the repeated labels without `names` still fails with E3008.
Check E3003 for `rate,Rate`, even with replacement.
Use `replace=true` only for the intended targets of a correction. If the set of names changes,
choose a fresh destination and point the new traces there. Leave unrelated project arrays intact.
Record `cd root.scan1` when switching to that folder. The runner accepts a
folder path or `cd ..`. Later local names resolve in the same folder on replay. A command that changes
the current folder leaves the displayed table, its selection and Quick Fit inputs
on the original data. Correcting those columns in place keeps the command folder.

## Graph and view actions

Use the [view example](../tests/lang/syntax/accept/m4-replay-view.figc)
and the [bar example](../tests/lang/syntax/accept/m4-replay-bars.figc).
For a selection change, record the resulting graph. Start with
`graph fig1 width=60mm height=45mm` and add `replace=true` when rebuilding that graph.
Choose a free ID on first creation. Rebuild in drawing order so the old ranges, hidden flags
and trace colors cannot leak into a new selection.

| Action | Recording | Check after replay |
|---|---|---|
| Accept the initial line plot | One `plot fig1 a vs x color=black` per selected Y, with its own name and palette color | Choose the first usable X that leaves a Y. Six eligible Ys give six lines. Seven give only the first. |
| Check or uncheck Y | Rebuild with the checked Ys in file order. Use `axis fig1 left label="value"` for several lines | Removing `a` leaves `b` black with its own axis label. The last Y stays checked. |
| Change X to the only Y | Rebuild with the resolved pair, e.g. `plot fig1 x vs b color=black` | Old numeric X becomes Y. If X was a date-time, use the first other usable numeric column. Rejecting an unsorted X keeps the old plot. |
| Switch date-time labels | `axis fig1 bottom time=calendar` or `time=elapsed` | Preserve the choice on Y changes. Changing X resets it. |
| Select text X, group or stack | One `plot fig1 reading vs sample style=bars color=black barmode=group` per Y. Use `barmode=stack` for a stack | Repeated `a` rows retain file order. Stacks accumulate negative and positive values separately. |
| Set category order | `axis fig1 bottom order=value`, or `data`, `name` or an explicit list | For the bar example, value order is m, z, a. The custom list gives a, z, m. Reject duplicates or omissions. |
| Count categories | `plot fig1 sample as="count" style=bars barmode=count`. Compare with `count(sample)` | Data order z, a, m gives 1, 2, 1. Skip missing strings. Value order breaks ties by first appearance. |
| Switch to histogram or update bins | `plot fig1 values1 as="count" style=bars barmode=histogram bins=2`. Compare with `histogram(values1, bins=2)` | Default 50. For two bins the centers are 0.5 and 1.5 with counts 1 and 3. Reject 0 and 100001. |
| Switch from bars to numeric X, then choose Lines | Record the histogram first, then rebuild with the selected X and default Ys | The line graph has no bar settings. The table keeps the original rows throughout. |
| Zoom, pan, reset, auto range, toggle log or click the legend | No command | The saved graph and default SVG stay unchanged. Reopening discards these choices. |
| Apply view to figure | `axis fig1 both xscale=log yscale=linear xlimits=-1..2 ylimits=0..10 hidden=["b"]` | One Undo restores both axes and visibility. The hidden trace remains in the graph. Use the exact limits below. |
| Export as defined or export an unchanged view | Only `export fig1 "fig1.svg"` | First SVG in the view example has both traces on linear axes. Keep any temporary view. |
| Export as shown | Apply the view first, then `export fig1 "fig1.svg"` | Second SVG has only `a` and a log X axis. Cancel adds nothing. If writing fails after Apply succeeds, keep the edit and omit the failed export. |

The stored graph keeps the original absolute paths. Counts and histograms refer to
one column on both axes. Use `as="count"` to give the resulting trace a stable name.
Grouped and stacked traces share one category column. Replacing a Y keeps its position.
The runner checks all series before publishing either a trace or its new category order.
A failed edit leaves the old graph and Undo history intact.

For `order=value`, sort by decreasing count or the largest finite value of the first Y
in each category. Break ties by first appearance. Categories with no finite Y come last.
Use [an explicit list](../tests/lang/graphs/multiline.figc) to fix the order of multiline labels.
For example, `textcells(["a\nb"])[0]` inside the list gives a label with a line break.
A plain string containing a backslash and `n` keeps both characters.
When the data changes, export rebuilds the bars from the original columns.
Keep surviving category names in their saved order and append new names in data order.
A histogram keeps the bin count and recomputes the width from the new values.
When a saved chart needs new labels or a new width, the worker returns a replacement
graph with the prepared bars. Apply that snapshot before publishing the matching points.
The worker checks the 100,000 bar and 256 KiB distinct label limits as it counts.
Before plotting, reordering or exporting, reserve the memory used by live columns and
loaded procedure files. During a preview or project switch, count the old table too.
An over-budget chart gives E5007 before any graph change.

On drop, test the [initial selection](../web/src/selection.ts) as well as manual changes.
If lines cannot be drawn, try the first text X. With no numeric Y or more than 100,000
default bars, use counts. A sole usable numeric column with no other X gives a histogram.
Test a category chart with log Y and hidden series. Both ranges stay automatic.
Log X, an X coordinate range or a fit on a category axis gives E5010.
With the histogram selected, numeric ranges and log settings work on both axes.

## Quick Fit and tables

| Action | Recording | Check after replay |
|---|---|---|
| Fit a line trace | [Fit example](../tests/lang/syntax/accept/m4-replay-fit.figc). Record the actual X, Y, model, closed range, optional sigma, edited starts and result folder | Four included pairs give intercept 2 and slope 3. The zero sigma lies outside the interval. Check the saved errors, covariance, residuals and curve. Compare both SVGs and their overlays. |
| Drag a fit edge, use arrow keys, follow the visible range or retry | Keep the last accepted `fit` in this series of requests | A slow older reply and a cancelled preview add nothing. A non-converged result still records the command and stores `converged=0`. |
| Turn the model off | `style fig1 y overlay=""` | A later SVG has no fitted curve. Saved results remain available. |
| Edit a cell | `y[0] = -0` | The sign survives save and replay. Invalid integer conversion changes nothing. |
| Paste a rectangle | [Paste example](../tests/lang/syntax/accept/m4-replay-paste.figc). Assign each destination slice from literal values read before the edit | Rows 1 and 2 of `y` receive 7 and NaN. Cells `grid[1, 1]` and `grid[1, 2]` receive 8 and 9. Undo restores both slices. |
| Paste into an empty column | Define a fresh array from a literal, as for `tag` | Four strings survive, including an embedded quote and an empty string. Replay needs no clipboard. Check the subsequent encoded paste below. |

For Quick Fit, use original finite pairs in data units even on a log plot.
Freeze the visible interval at the accepted request. Use seconds from the first valid timestamp
for date-time X. Keep automatic starts implicit. Store edited starts at full precision by parameter name.
Coalesce consecutive requests for the same graph and series until another persistent action,
save or export needs the result. Then keep that entry. A later refit into the same result folder
needs `replace=true`. Check two exports separated by a refit. Each must retain its own curve.

## Time origin and fit units

Use this `times.csv` with the [time example](../tests/lang/syntax/accept/m4-replay-time.figc).

```csv
time,signal
,0
2025-01-01 23:59:59,0
2025-01-02 00:00:01,1
2025-01-02 00:00:02,4
2025-01-02 00:00:03,7
2025-01-02 00:00:04,4
2025-01-02 00:00:05,1
```

Read the first valid timestamp from the full column before filtering Y, choosing a range or dropping missing rows.
Calendar labels need a whole second for the time origin. Reject a fractional
origin with E4005 before publishing the graph. Elapsed mode keeps the fraction.
Keep the original Unix seconds and the leading NaN in the array. Subtract 1735775999 from each valid X for display and fitting.
The first two plotted X values are 0 and 2. Calendar mode sets `axes.xTimeOrigin` to 1735775999.
Elapsed mode clears that field and labels X in seconds. The typed X column still determines the origin.
Both exports use the same five selected X values from 2 through 6 and the same fitted parameters.
In particular the initial center is 4.25 seconds from the origin. Avoid rebasing it to the first selected point.
Use this convention for the bounds of time parameters too. An index selection still counts original rows.
A missing origin or a time setting on numeric X fails before changing the figure.
A calendar origin must be a whole second in years 1 through 9999.
All traces must share the same date-time X column. Adding or replacing a trace checks the
saved origin even after removing the last trace. Binding a fit, exporting a graph,
saving a project and opening a project all check the current column.
You can still clear an overlay if the calendar origin is stale.
Replacing the only trace can switch to another date-time column with that origin.
If other traces remain, the new trace must use their X column.
Changing the column type or its first valid timestamp gives E4005 before writing the file.
After editing the timestamps, run `axis fig1 bottom time=calendar` again to save the new origin.
A calendar axis cannot switch to log X. First request elapsed seconds.

## Exact views and bar inputs

Apply `axis fig1 both` through one reversible graph operation.
Use all five options even when one axis or the legend is the only change.
Resolve every trace name before committing. A missing trace gives E3001.
On failure the graph, view, undo stack and history stay unchanged.
Undo restores both previous axes and the complete visibility set in one step.
The `hidden` list uses trace order. An empty list shows all traces.

In the view example, the first applied X range has limits −1 and 2 in log space.
The ordinary `range=0.1..100` on a log axis denotes the same values in data units.
The next view uses exponents 0 and 1e-18. Both would round to 1 as binary64 data limits.
Keep the distinct exponents through formatting, graph JSON and replay.
Reject mixed fixed and automatic limits, open bounds, nonfinite values and zero or negative spans.
Category views require two automatic ranges and linear X. Hidden series and log Y remain valid.

A bar graph keeps one mode for all its traces. Reject a line in a bar graph and incompatible bar modes with E4005.
For group and stack, keep each Y path and the shared category path.
For count and histogram, set both trace paths to the original input and name the trace `count`.
Keep the ordered labels or the requested bin count and computed width in `axes.bars`.
Recompute from those paths when the data changes. Changing a bin count to 0 or 100001 fails before replacing the graph.

## Fit overlays

Record the fit and its binding as one GUI edit. An export or save ends the coalescing window.
A failed final request leaves the last committed result in place. Ignore replies for superseded requests.
The summary of a fit is a comment in the formatted history.
Include parameter errors and chi-square. A rejected command keeps the last fit group open.
Export during an initial-value preview writes the data alone. The recorded commands
clear the bindings for that export and restore them immediately afterwards. Only the accepted fit and binding run again.

The trace stores the result folder path. Bind only after checking the folder and the complete set of parameters.
Read `model_name`, `range_min`, `range_max` and the named parameters from it.
Use [the same sampler as Quick Fit](../crates/figlab-core/src/fit/overlay.rs).
For point `i` from 0 through 1024 set `f = i / 1024`. Use the exact final endpoint.
For the other points use `lo + f * (hi - lo)` if the span is finite.
Otherwise use `lo * (1 - f) + hi * f`. A nonfinite model value breaks the line.
Reject a curve without any finite values. Hide the overlay with its trace. Clearing the binding keeps the result folder.

In the fit example the fitted values in `fit1.curve` have five slots. Each overlay has 1,025 samples.
The first runs from X = 0 to 3. The second runs from X = 1 to 4.
A refit must leave the bytes already written to `first.svg` unchanged.
Treat an unknown folder as E3001. Reject a point selection on the overlay command with E4005.

The [overlay test](../tests/lang/graphs/fit-overlay.figc) replaces a result without a second
`style` command. The next export reads the changed range. Its observed samples keep the same positions.
The [failure test](../tests/lang/graphs/fit-failed.figc) stops before the second export.
The [time test](../tests/lang/graphs/fit-time.figc) checks a Gaussian peak in both time modes.
The native and wasm tests compare SVG bytes and the plotted endpoints and midpoint.

## Pasting text

Open **Table** to work with the arrays in a project. The table also works before opening a file.
A fresh Quick Plot uses the original samples for viewing and copying. It loads
the project module on the first edit, command or save. Arrays outside the displayed
folder show their full paths, even if they are in `root`.
Select a cell and press Enter to edit it. Use **Missing** to clear a sample.
Use Shift+Enter for a line break in a text cell. Press Escape to cancel.
The table shows and copies calendar times with a `T` separator. Enter a date and time
as `YYYY-MM-DDTHH:MM:SS` or enter seconds since 1970. Fractional times use seconds
so copying them keeps all digits. Signed zero and infinities use `-0`, `inf` and `-inf`. Integer cells outside the safe integer range
can be read and copied exactly. Edits to integer arrays require safe integers.

Shift-click or Shift+Arrow selects a rectangle. Copy as TSV with the usual shortcut.
To paste, select the top left cell of the destination. Use **New column** to start
at row 0 of the blank column. Optionally enter a name and press Enter before pasting.
This creates one vector in `root` per pasted column. Automatic names start at `column1`
and skip existing names. An exact duplicate gives E3008. A case-only conflict gives E3003. A new column with only numbers and missing values becomes numeric.
Other new columns contain text. An existing column keeps its type and length.

Use tabs between cells and a line break between rows. Quote a field containing tabs,
line breaks or quotes. Double a quote inside a quoted field. An unquoted empty field is missing.
A quoted empty field is empty text. A paste can cover up to 256 rows and 64 columns.
Both the clipboard text and the generated commands must fit in 8 MiB of UTF-8.
The worker checks every assignment together, including the resulting graph.
For example, a change to the time origin of a calendar axis fails without changing any cell.

Read every cell before writing a slice. Split the rectangle into destination columns or rows in order.
Use one-element ranges for single missing cells. A missing string has no scalar value.
Encode the original cell contents after parsing the clipboard table. Use the following spelling inside `textcells`.

| Cell | Source string |
|---|---|
| Missing | `"\N"` |
| Empty | `""` |
| Two lines | `"first\nsecond"` |
| Literal backslash then n | `"\\n"` |
| Literal backslash then N | `"\\N"` |
| A tab or CRLF inside a cell | `"a\tb"` or `"a\r\nb"` |

Double embedded quotes as usual. Escape each original backslash once.
Reject an unknown escape or an incomplete pair with E4010. Reject a numeric vector with E4004.
A paste must survive a save and replay without a clipboard or an external file.
Each GUI paste commits all assignments together. A bad cell in the last column cancels the entire edit.

The worker stages edits against a copy of the name index. It shares the original
array buffers until the first write. It reserves space for parsing, old samples,
function files and the new table index. New array names must work on every
supported file system. Names such as `aux` give E5007 before any write.
The worker checks affected saved graphs and the current graph before committing.
For example, an edit cannot leave a count chart without categories or change
the first timestamp of a calendar axis. Rejected edits leave the table,
graph and command history intact.

## Undo and Redo

Use **Undo** (Ctrl or Command + Z) and **Redo** (add Shift, or use Ctrl + Y).
Input fields and the command editor keep their own text history.
Opening a file or project starts a new stack. Saving keeps the stack.

One accepted command, selection change, import correction or paste is one step.
Applying a view restores both axes and trace visibility together.
Repeated changes to the same fit form one step until the recording starts a new group.
A preview, cancelled action, failed command or temporary view adds no step.
A script stops at its first error. Earlier successful statements remain separate steps.
Undo restores the matching command history. Redo follows the same steps forward.
A new edit or a recorded read or export ends the redo branch.
Undo does not change files already written, folder access or saved procedure definitions.

The page keeps inverse graph operations and the matching part of the recording.
The worker owns the data. It rebuilds plot caches from the restored values.
If a command leaves a chart without usable data, the chart stays hidden until
another edit or a history step restores valid values.

Graph changes have no fixed step limit. Data steps share 100,000,000 bytes
across Undo and Redo. Count the larger of the old and new project data,
including names, column descriptions and shared array buffers, for each step.
For a pending fit, reserve two full arrays for the curve and residuals,
their unit strings and 256 KiB for the other results.
This is a conservative estimate even for a single cell.
Discard the oldest steps first. If a single edit cannot fit, keep the edit
and clear older steps. A notice explains the limit. Later graph edits still work.

## Release checks

Run `mise run check` first. From the repository root, use the production
build and the release CLI for these checks. The web job runs them on Linux.

- `node tools/check-m4.mjs` compares the command table with CLI help and
  the project module. It checks name conflicts, error codes and positions,
  model expressions, canonical formatting and the six replay scripts.
- `node web/e2e/editor.mjs` exercises CodeMirror and the language worker.
- `node web/e2e/project.mjs` covers folder saves, reopen, data edits,
  source access and failed writes. `node web/e2e/undo.mjs` checks restored
  plots, data, keyboard shortcuts and history.
- `node web/e2e/replay.mjs` checks the version in About. It exports each
  figure in Chrome. For every export it runs the history up to that point
  in a fresh CLI project and compares SVG bytes. At each save it compares
  the reopened project with a fresh browser replay and checks values with
  the CLI. This includes editing a matrix, undoing a saved paste and
  saving the new branch to the same folder.

The Chrome tests use synthetic data and private browser folders.
Also try the standard folder picker in Chrome. On the deployed site check
the [M2 export](../tests/figures/m2/README.md) in Chrome, Firefox and Safari.
Compare the saved SVG with the CLI output. Record the commit and browser
results before tagging a release.
