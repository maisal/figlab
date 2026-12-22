# Draw data

The Rust types and encoder live in [figlab-draw](../crates/figlab-draw/src/lib.rs).
They have no font dependencies. The [render module](../crates/figlab-render/src/text.rs)
shapes each label and extracts the outlines in Rust on both targets.
See [spec.md 9.1](spec.md#91-pipeline) and [ADR 0010](adr/0010-text-shaping-pdf-and-fallback-font.md).

## Text section, version 1

M2 uses [Arimo Regular](fonts.md) for a single left-to-right run per label.
All fields are little-endian. There is no padding. In TypeScript, use a
`DataView` on render memory with the little-endian flag set. Check the magic
and version before reading counts. Renew the view after calls that may grow memory.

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
