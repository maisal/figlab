# Draw data

The Rust types and encoder live in [figlab-draw](../crates/figlab-draw/src/lib.rs).
They have no font dependencies. The [render module](../crates/figlab-render/src/text.rs)
shapes each label and extracts the outlines in Rust on both targets.
See [spec.md 9.1](spec.md#91-pipeline) and [ADR 0010](adr/0010-text-shaping-pdf-and-fallback-font.md).

All fields are little-endian. There is no padding. In TypeScript, use a
`DataView` on render memory with the little-endian flag set. Check the magic
and version before reading counts. Renew the view after calls that may grow memory.

## Figure, version 2

[`Figure::encode`](../crates/figlab-draw/src/figure.rs) writes the header,
then the strokes, then one [text section](#text-section-version-1).
Positions are in pt (1/72 inch) from the top left of the page.
The x coordinate increases to the right and y increases downwards.
Scale the whole page to fit the canvas. The page already includes the margins.

| Header field | Type | Meaning |
|---|---|---|
| magic | 4 bytes | ASCII `FLDG` |
| version | u16 | 2 |
| widthPt, heightPt | 2 × f64 | Full page size |
| plotXPt, plotYPt | 2 × f64 | Top left of the plot |
| plotWidthPt, plotHeightPt | 2 × f64 | Plot size without margins |
| strokeCount | u32 | Number of strokes |

Each stroke has these fields in order.

| Field | Type | Meaning |
|---|---|---|
| kind | u8 | 0 for axis, 1 for tick, 2 for line trace |
| rgb | 3 × u8 | Red, green and blue, each from 0 to 255 |
| widthPt | f64 | Stroke width |
| pointCount | u32 | Number of vertices |
| points | pointCount × 2 × f64 | Consecutive x, y pairs in page coordinates |

Start with a white page. Draw the strokes in order in their own colors with
round joins and butt caps. Start a fresh path for each stroke. Use
`moveTo` for the first point and `lineTo` for the rest. A lone point
has no marker. Draw the text last, in black.

Version 2 adds the three color bytes to every stroke. Axes and ticks are
black. Each segment of a trace uses the RGB color in the graph. SVG uses
the same color, with black inherited from the enclosing group.

## Bars

Bar charts use the same packed xy pairs, one series per visible trace.
Category x values are zero-based tick indices in display order. Keep repeated
indices adjacent, with the same order in every series. A missing y keeps
its slot. Histogram x values are numeric bin centers.

The layout uses a vertical trace stroke for each clipped rectangle. The
stroke is centered in the rectangle and its width is the rectangle width.
Butt caps keep its ends at the requested heights on Canvas and in SVG.
The worker uses the same rectangles when finding the nearest bar.

## Line inputs and layout

On the main thread, `Renderer.draw_lines` and `Renderer.export_svg_lines`
take a graph as JSON, a `Float64Array` of consecutive x, y pairs, and a
`Uint32Array` of pair counts. For a screen draw, send one count for each
trace in the supplied screen graph. For export, keep the whole graph but
send counts and points only for visible traces, in graph order. Selections
can have different lengths. A count can be zero. The counts must cover
the input exactly. Missing samples count as pairs, like any other sample.
Select points at screen resolution for drawing and export resolution for SVG.

[`layout`](../crates/figlab-render/src/layout.rs) takes one prepared xy
array for each visible trace in graph order. Use the saved ranges and scales.
Filter out traces with `visible=false` before point selection. Use the
saved x interval at export resolution, in log10 units for log x. If hiding
traces leaves no drawable pair, use 0 to 1 for automatic limits in plot units.
A non-finite value in either column breaks the stroke. Only finite pairs
contribute to either range. All traces share the same two ranges.
With automatic limits, the x range spans the data. The y range adds
5% of the span at each end. For a constant coordinate, add 5% of its
absolute value on each side, or 1 if that step rounds to zero.
Clamp the ends to finite values. With no finite pair use 0 to 1 on both axes.

For a temporary screen view, `Renderer.draw_view` takes the same inputs
as `draw_lines` and a fourth argument, a `Float64Array`. An empty array
selects automatic ranges. Otherwise pass `[xMin, xMax, yMin, yMax]` in data
units. Each pair must be finite and strictly increasing. Use the given
ranges without padding, even if the selection is empty. Recompute the ticks.
Clip each line segment to the plot, including the segments to neighbors
beyond the visible x range. Start a new stroke when a line reenters the plot.

`Renderer.view_bounds()` returns the four effective bounds of the last
successful draw, including automatic bounds. It returns an empty array
before the first draw. The bounds are separate from the FLDG bytes.
A temporary view leaves the graph and SVG export unchanged.
Export does not replace the screen bounds.

`Renderer.draw_scaled` takes the same inputs as `draw_view` followed by
two booleans, `log_x` and `log_y`. Pass the original sample values.
On a log axis the renderer takes log10 before finding ranges and clipping.
The supplied bounds and the result of `view_bounds()` use log10 units on
that axis. For example, bounds of 0 to 2 display values from 1 to 100.
A zero or negative value on a log axis breaks the stroke and excludes
the pair from both ranges. If no usable pair remains, automatic log ranges
fail and the previous draw stays available. Explicit ranges can show an
empty plot. A constant log coordinate gets half a decade on each side.

`Renderer.draw_scaled` and `Renderer.export_svg_lines` take one more
optional argument for Quick Fit. Pass a flat array of at most 1,025 xy pairs
in the original units. A missing model value becomes NaN and breaks the line.
Draw this curve after the data as a 1.25 pt trace in #be3050. Use the same
scales and clip to the plot. The fit does not affect automatic bounds.
Omit the curve if its series is hidden. Omit initial-value previews on export.

Log tick labels show the original values. Use powers of ten when at least
two are visible. For narrower views, choose ticks in the original units
and space them by their logarithms.

Draw the left and bottom axes as one 0.75 pt stroke with three vertices.
The round join connects the axes at the lower left. Ticks point inward.
The visible length is 3.5 pt from the inner edge of the axis line, as in the
[common style](../tests/figures/README.md#common-style).
The path runs 3.875 pt from the centerline, capped at the opposite plot edge.

Linear major steps use 1, 2 or 5 times a power of ten. Allow for rounding at
both ends of the range and keep ticks within the plot. Use one number
format and one decimal precision per axis, including zero. If shaped labels
would overlap, keep every second, third or later tick until they fit.
Count from zero when it is a tick. Otherwise count from the first tick.
On a plot too narrow for two labels this leaves a single tick and label.

Center the bottom title below the plot. Rotate the left title by −90°
around its baseline origin. Leave 4 pt between the titles and the tick
labels. If both titles extend into the lower left corner, shift the left
title up to clear the bottom title. Measure all labels before adding 3 pt
of page padding. SVG uses the same positions and sets `textLength` from
the shaped advance. One SVG viewBox unit equals one pt.

## Text section, version 1

M2 uses [Arimo Regular](fonts.md) for a single left-to-right run per label.
`TextData::encode` writes a header, the outlines, then the runs.

| Header field | Type | Meaning |
|---|---|---|
| magic | 4 bytes | ASCII `FLTX` |
| version | u16 | 1 |
| unitsPerEm | u16 | Font units in one em |
| outlineCount | u32 | Number of distinct glyph IDs |
| runCount | u32 | Number of runs |

### Outlines

Each outline starts with the glyph ID (u32) and command count (u32).
IDs appear in ascending order. Each command has a verb (u8) followed
by its coordinates (f32, font units, y up).

The bundled font has empty outlines for the space and for glyph 0 (`.notdef`).
In M2 a missing symbol such as ∝ therefore leaves a blank on Canvas.
Keep both glyphs in the layout with their advances and clusters.
The original text remains available to SVG. The fallback font comes in M5.

| Verb | Coordinates | Canvas operation |
|---|---|---|
| 0 | x, y | `moveTo` |
| 1 | x, y | `lineTo` |
| 2 | cx, cy, x, y | `quadraticCurveTo` |
| 3 | cx1, cy1, cx2, cy2, x, y | `bezierCurveTo` |
| 4 | none | `closePath` |

### Runs

Each run contains these fields in order.

| Field | Type | Meaning |
|---|---|---|
| font | u8 | 0 for Arimo Regular |
| sizePt | f64 | Font size in pt |
| xPt, yPt | 2 × f64 | Baseline origin in pt from the top left of the page, y down |
| rotationDeg | f64 | Clockwise degrees about the origin |
| widthPt | f64 | Total advance with kerning |
| ascentPt, descentPt | 2 × f64 | Distances above and below the baseline for layout |
| textLength | u32 | Byte length of the original label |
| text | textLength bytes | UTF-8, no terminator |
| glyphCount | u32 | Number of glyphs in drawing order |
| glyphs | glyphCount records | Each record is 28 bytes |

A glyph record holds three u32 values (ID, start, end) and two f64 values
(x and y in pt relative to the run origin, y down, before rotation).
The half-open range `[start, end)` identifies the cluster in the UTF-8 bytes
of this run. All glyphs of one cluster share the range.
Slice the UTF-8 bytes before decoding them. JavaScript string offsets count UTF-16 units.

Canvas caches one `Path2D` per glyph ID. Translate to the run origin, rotate,
then translate by each glyph's position. Scale its outline by `sizePt / unitsPerEm`
in x and the negative of that factor in y. Fill the path.
SVG keeps the original text as escaped `<text>` and uses the same layout.
Neither output needs to measure the label again.
