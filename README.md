# figlab

figlab is a graph tool that runs in the browser. It has two goals:

- Plot CSV and similar files quickly, as a first check of measurement data.
- Make figures that are good enough for papers.

Everything runs in your browser. Your data is never sent to a server.
A command line tool, `figlab`, gives the same results as the browser app.

## Status

Quick Plot detects the separator, header, units and column types in a text table.
Use UTF-8 or Shift_JIS. For lines, choose an ascending numeric or date-time X
and check one or more numeric Y columns.
Date-time fields accept `YYYY-MM-DD HH:MM:SS` and `YYYY-MM-DDTHH:MM:SS`.
In a whitespace-delimited table, quote a timestamp that contains a space.
Quick Plot labels the X axis with dates and times without changing time zones.
Use **X-axis labels** to switch to elapsed seconds. SVG uses the same labels.

Choose a text X for grouped bars, stacked bars or category counts.
Try [hardness.csv](tests/figures/fig05-grouped-bars/data/hardness.csv) and change **Category order**.
For a numeric X, choose **Histogram** under **Chart type** and set the bin count.
If a file cannot draw a line because X is out of order, choose **Plot histogram**.

Category labels stay in place. For lines and histograms, drag a box or use the wheel to zoom. Hold Space and drag to pan. Double-click to reset.
Use the legend to hide a line or double-click to isolate it. Press L over an axis to switch to a log scale.
Move over a sample to read its values. Press H to compare lines at the same X.
Click to pin a reading, use Ctrl+C or Command+C to copy it and press Escape to clear pins.
When the view changes, **Save SVG** offers two choices.
**Export as defined** uses the figure settings.
**Export as shown** first saves the ranges, scales and visible series to the figure.
**Apply view to figure** saves them without downloading a file.
Use **Auto range** to clear saved limits, then apply the view again.
Tooltips stay out of the SVG.

For a line plot, choose a model in **Quick Fit** to fit the first visible series.
Hold F and drag across the plot to select an X range. Move either edge to refit.
Choose a different series or a column of standard deviations if needed.
Use **Copy** to paste parameters, errors and units into a spreadsheet.
**Edit initial values** lets you preview the starting curve and retry.
Open **Model details** to see the formula, parameter units and initial estimates.
Only the fitted curve goes into the SVG. Choose no model to remove it.

Choose **Help** to search commands, functions and fit models alongside your plot.
Use **Reference** to open the same topics in a separate tab.

Open [Quick Plot](https://maisal.github.io/figlab/).
Drop the [example CSV](tests/import/utf8_bom.csv) onto the page and choose **Save SVG**.
For several traces, try [simple.csv](tests/import/simple.csv) and toggle **error** in the Y column.
The [command-line example](tests/lang/m2/README.md) shows how to draw the same plot
with `figlab run` and compare the two files.
Use `figlab help` to list topics. Try `figlab help fit` for the options or
[`figlab help gauss --json`](docs/catalog.md#looking-up-a-topic) for a model description.

## Development

The tools are pinned with [mise](https://mise.jdx.dev). History is managed with [jj](https://jj-vcs.github.io/jj/).

```sh
mise install       # install the pinned tools
mise run check     # run all checks; they must pass before you push
mise run dev       # start the web app locally
```

## Documents

- [Commands, functions and fit models](https://maisal.github.io/figlab/reference.html)

- [Requirements](docs/draft.md)
- [Specification](docs/spec.md)
- [Command language](docs/language.md)
- [Development process](docs/development.md)
- [Roadmap to the MVP](docs/roadmap.md)

## Contributing

Read [AGENTS.md](AGENTS.md) and the [development process](docs/development.md) before you start.
To report a security problem, see [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
