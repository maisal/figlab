# Quick Plot replay cases for M4

This is a test plan and a proposal for [#126](https://github.com/maisal/figlab/issues/126).
It covers the actions in the M3 browser and the table edits planned for M4.
[The command table](../spec/commands.json) and [language.md](language.md) define the language.
The examples below use existing forms. The last section lists gaps that need decisions
before the browser can record every action. The M2 runner supports only [a subset](spec.md#671-csv-to-svg-in-m2).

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

The linked examples under `tests/lang/syntax/accept/` check **parsing only**.
Their setup arrays stand in for imported columns. The comparisons here are execution tests
to add as the runner and browser gain support.

## When to record

Keep one ordered history for commands and accepted GUI actions ([spec.md 6.6](spec.md#66-history)).
Use the compute worker to format commands. Keep large arrays there.
Apply graph operations through Rust on the main thread. A command that changes the graph
waits for its reply before the next statement runs
([ADR 0012](adr/0012-data-transfer-between-workers.md), [ADR 0016](adr/0016-graph-operations-in-rust.md)).

For concurrent edits, we propose using the order in which changes become visible.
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
Propose assigning a fresh source name for the drop unless the same file is already bound.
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
propose a fresh destination and point the new traces there. Leave unrelated project arrays intact.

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
| Switch date-time labels | Record the bottom axis mode (gap T below) | Preserve the choice on Y changes. Changing X resets it. |
| Select text X, group or stack | One `plot fig1 reading vs sample style=bars color=black` per Y plus the bar mode (gap B) | Repeated `a` rows retain file order. Stacks accumulate negative and positive values separately. |
| Set category order | `axis fig1 bottom order=value`, or `data`, `name` or an explicit list | For the bar example, value order is m, z, a. The custom list gives a, z, m. Reject duplicates or omissions. |
| Count categories | Record the input and count mode (gap B). Check against `count(sample)` | Data order z, a, m gives 1, 2, 1. Skip missing strings. Value order breaks ties by first appearance. |
| Switch to histogram or update bins | Record the numeric input and actual bin count (gap B). Check against `histogram(values1, bins=2)` | Default 50. For two bins the centers are 0.5 and 1.5 with counts 1 and 3. Reject 0 and 100001. |
| Switch from bars to numeric X, then choose Lines | Record the histogram first, then rebuild with the selected X and default Ys | The line graph has no bar settings. The table keeps the original rows throughout. |
| Zoom, pan, reset, auto range, toggle log or click the legend | No command | The saved graph and default SVG stay unchanged. Reopening discards these choices. |
| Apply view to figure | Record changed `axis` settings and `style fig1 b visible=false` or `visible=true` together (gap V) | One Undo restores both axes and visibility. The hidden trace remains in the graph. Test log limits (gap L). |
| Export as defined or export an unchanged view | Only `export fig1 "fig1.svg"` | First SVG in the view example has both traces on linear axes. Keep any temporary view. |
| Export as shown | Apply the view first, then `export fig1 "fig1.svg"` | Second SVG has only `a` and a log X axis. Cancel adds nothing. If writing fails after Apply succeeds, keep the edit and omit the failed export. |

On drop, test the [initial selection](../web/src/selection.ts) as well as manual changes.
If lines cannot be drawn, try the first text X. With no numeric Y or more than 100,000
default bars, use counts. A sole usable numeric column with no other X gives a histogram.
Test a category chart with log Y and hidden series. Both ranges stay automatic.
Log X, an X coordinate range or a fit on a category axis gives E5010.
With the histogram selected, numeric ranges and log settings work on both axes.

## Quick Fit and tables

| Action | Recording | Check after replay |
|---|---|---|
| Fit a line trace | [Fit example](../tests/lang/syntax/accept/m4-replay-fit.figc). Record the actual X, Y, model, closed range, optional sigma, edited starts and result folder | Four included pairs give intercept 2 and slope 3. The zero sigma lies outside the interval. Check the saved errors, covariance, residuals and curve. See gap F for the SVG. |
| Drag a fit edge, use arrow keys, follow the visible range or retry | Keep the last accepted `fit` in this series of requests | A slow older reply and a cancelled preview add nothing. A non-converged result still records the command and stores `converged=0`. |
| Turn the model off | Clear the overlay binding (gap F) | A later SVG has no fitted curve. Saved results remain available. |
| Edit a cell | `y[0] = -0` | The sign survives save and replay. Invalid integer conversion changes nothing. |
| Paste a rectangle | [Paste example](../tests/lang/syntax/accept/m4-replay-paste.figc). Assign each destination slice from literal values read before the edit | Rows 1 and 2 of `y` receive 7 and NaN. Cells `grid[1, 1]` and `grid[1, 2]` receive 8 and 9. Undo restores both slices. |
| Paste into an empty column | Define a fresh array from a literal, as for `tag` | Four strings survive, including an embedded quote and an empty string. Replay needs no clipboard. See gap S. |

For Quick Fit, use original finite pairs in data units even on a log plot.
Freeze the visible interval at the accepted request. Use seconds from the first valid timestamp
for date-time X (gap R). Keep automatic starts implicit. Store edited starts at full precision by parameter name.
Coalesce consecutive requests for the same graph and series until another persistent action,
save or export needs the result. Then keep that entry. A later refit into the same result folder
needs `replace=true`. Check two exports separated by a refit. Each must retain its own curve.

## Proposed additions and acceptance cases

These proposals do not add syntax. Agree on the command and graph contracts before implementing them.
Update the command table, documentation and positive and negative tests together.

| Gap | Smallest proposed change | Case to add |
|---|---|---|
| T. Date-time X | Add a calendar or elapsed choice to the bottom axis. Derive the origin from the typed source array. | Load a missing timestamp followed by `2025-01-01 23:59:59` and `2025-01-02 00:00:01` in single CSV fields. Both modes plot 0 and 2. Calendar sets `axes.xTimeOrigin` and stays linear. Elapsed clears it, labels the axis in seconds and allows log X. The table keeps absolute times. |
| R. Date-time ranges and fits | Define the X units for both `axis` and `fit` on a date-time array. Use seconds from its first valid timestamp, including the fit interval and time-valued starting parameters. Keep the same origin when the selection changes. | Extend the previous example with samples at 3, 4, 5 and 6 seconds. Fix the X range at 2 to 6 seconds. Use Y values 1, 4, 7, 4 and 1 at the five selected times. Fit a Gaussian with an edited starting center of 4.25 seconds. Compare the included points, the starting center and the final parameters in calendar and elapsed modes. The fit must use neither Unix timestamps nor a new origin at 2 seconds. |
| V. Apply both ranges | Provide one reversible graph operation that commits both ranges, scales and visibility together. Lines 9 and 10 of the view example only test syntax. Applying the first `axis` alone would mix a fixed range with an automatic one, which [the graph model](../crates/figlab-graph/src/model.rs) rejects. | Start with two automatic axes. Apply the two fixed ranges and hide `b` in one step. Check the export, then undo once to restore both automatic axes and `b`. If either range is invalid, leave both axes, visibility and history unchanged. |
| B. Bar settings | Add a bar mode to the graph and a bin count for histograms. For counts and histograms let one bar trace name the input column. | Compare `axes.bars.kind`, ordered labels or bin count and width. Both paths of the trace named `count` point at the input. A separate array made by `count` or `histogram` alone changes the paths. Reject a line mixed with bars (E4005). |
| F. Quick Fit overlay | Let a trace refer to a fit result folder and allow clearing that reference. Store the reference with the graph and sample the model over the selected interval. | [M3 draws 1,025 points](../crates/figlab-wasm-compute/src/fit.rs). The fit example has only five samples in `fit1.curve`. Compare both endpoints and gaps in the overlay. Hiding the fitted series hides its overlay in the SVG. Exclude previews. |
| L. Log limits | Use data values for `axis` as specified. For a view that cannot round-trip this way, propose an explicit option for plot limits. | `range=0.1..100` stores exponents −1 and 2. Test two distinct exponents that both round to 1 in data units. Preserve distinct stored limits. |
| S. Text values | Provide a way to construct a missing string element and a way to express line breaks in strings. | Distinguish absent text from `""`. Round-trip a real newline and a literal backslash followed by n. The current language has no backslash escapes. |
