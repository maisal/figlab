# Language conformance tests

These tests define how an implementation of the figlab command language must behave (docs/language.md 10.4).
Run the syntax and execution cases from the repository root with a native build.

```sh
mise exec -- cargo run --locked -p figlab-cli -- test tests/lang
```

`figlab test <dir>` searches the directory and its subdirectories for pairs.
It reads the source bytes unchanged and parses each file separately.
It compares the diagnostics in order and reports the first difference in each failing case.
Reports follow expected file path order. The command prints a count of passes and failures.
Exit status is 0 on success, 1 on failure and 2 for incorrect usage.
An empty suite, an incomplete or ambiguous pair, a malformed expectation or a link inside the tree fails the run.
An empty source file is a valid case.

The CLI supports `parse` and `check` for both file kinds. In `run` it executes the [M2 commands](m2/README.md),
[expression statements, definitions and assignments](#expressions) and [graph edits](graphs/).
The graph cases export SVGs from multiple traces, date-time columns and a named fit curve.
They check file names, the original time data and the positions of missing or duplicate traces.
A changed time origin also has to stop export before writing the file.
The CLI integration tests also check the SVG paths and labels.
A `.figf` file in `run` mode fails as unsupported.
The Rust CI job runs the CLI on `tests/lang` through its integration tests.

### Running the same cases on wasm

Run `mise run conformance` at the repository root.
The web CI job also runs this task through `mise run check:web`.
The task builds the native CLI and a separate wasm example for testing.
Both use the same Rust parser, runner, graph rendering and result checks.
The example embeds the bundled Arimo font. The app does not ship this module.

The [documentation test](examples.mjs) reads the code blocks marked `figc` or `figf`
in [language.md](../../docs/language.md) and [spec.md](../../docs/spec.md).
Both targets check each block as a separate document. A loop or an export
in a documentation example is checked without executing it.
The [project functions example](../../docs/functions.md) also runs in a fresh
project on both targets. The test uses the documented procedure file and
checks the scalar and vector results.

[The Node host](check.mjs) runs the native suite first to validate the file tree.
It passes the original source and expectation bytes to wasm.
Only a `run` case asks the host to list its input files.
The host binds a reader to each listed file and passes the bytes only when requested.
A script may expect a missing file error. Failure to read an existing fixture always fails the case.
Each case gets its own virtual project. The host checks the case count against the CLI report.
It also changes one expected sample in memory and checks that wasm reports the mismatch.
The [graph test](graphs.mjs) also runs selected scripts with the real CLI in separate
temporary projects. It compares fresh SVGs byte for byte with the wasm exports.
Only the listed scripts run this way. The test sets the input and output paths itself.
The [view case](graphs/view.figc) hides, restores and removes a trace.
The [bar case](graphs/bars.figc) covers grouping, stacking, counts and a numeric histogram.
The [multiline case](graphs/multiline.figc) keeps empty labels and skips missing cells.
Both check the number of drawn bars. A changed trace ID must fail the graph comparison.
The [time case](graphs/time.figc) switches from calendar labels to elapsed seconds.
The [curve case](graphs/curve.figc) plots the five samples of `root.fit1.curve`.
The last X lies outside the fitted range. Its fitted value is 14 and its observed value is 20.
The test also changes one byte in memory to check that a difference fails the comparison.
The [overlay case](graphs/fit-overlay.figc) checks 1,025 samples, a refit, hiding and clearing.
The [time fit](graphs/fit-time.figc) checks the model peak on two sets of labels.
A [failed refit](graphs/fit-failed.figc) preserves the earlier export.
The [M2 figure tests](../figures/m2/README.md) still compare the reviewed reference SVG.

### Script inputs and outputs

Each `run` case starts with an empty session and graph model.
The optional `graphs` field lists the complete saved graphs at the end of execution.
Both targets deserialize each entry as a stored graph and compare the typed models.
They compare graphs by ID and traces in drawing order. An empty list requires no graphs.
A case can have an `inputs/` directory next to the script.
Each directory under `inputs/` names a source and holds its input files.
All files under `inputs/` are fixture data, even names ending in `.figc`, `.figf` or `.expected.json`.
The host checks `inputs/procedures/*.figf` together before running the script.
See [cross-file calls](functions/calls.figc). A bad procedure or an error inside
its body fails the case. Expected diagnostic positions refer to the script.
The CLI reads other files on demand. Their modification time in the test is zero.
For example, `m2/inputs/raw/utf8_bom.csv` makes the CSV available under the source `raw`.
The [import cases](imports/) exercise `source` and `load` on the CLI and wasm.
The synthetic `precise.npy` file stores four big-endian unsigned 64-bit integers in Fortran order.
Its first value is the maximum unsigned 64-bit integer. A conversion through binary64 would round it.
Scripts can only read from this fixture map.
The host renders SVGs in memory and records the set of paths written before the first error.
It compares those paths to `outputs` in any order. The virtual host writes no files.
The wasm test module also returns the names and SVG text in export order.
The `help` command resolves its topic as usual. Only the test report goes to standard output.
The runner tests also exercise the same M2 cases with a separate host.
`mise run check:lang` separately checks the schema, folder rules, known error codes and line numbers.

The Rust tests in `figlab-lang` run the lexer and parser on every file in `syntax/`.
They read the original bytes and compare the error codes and physical positions in order.
The lexer checks E1xxx. The parser combines lexical and syntax errors and checks the full list.
The tests also parse the examples and model formulas from `spec/commands.json`.
Run `cargo test -p figlab-lang --test syntax` for these tests alone.

The parser reads the command names from `spec/commands.json` at build time.
A later check resolves names and detects reserved names (E3004).
The parser also accepts `..` as a positional argument. The command checker reports E4008 outside `cd`.
The tests in `crates/figlab-lang/tests/parser.rs` check tree shape and recovery after errors.
To bound stack use, this implementation allows 128 active levels of expressions, option lists and records.
The outer expression counts as one level. A deeper level gives E2001 at its start.
Operator chains and flat `else if` chains use explicit stacks. Their length does not count toward this limit.
A separate limit of 128 open `for` blocks bounds the stack used to format or drop the statement tree.
Each deeper header gives E2001 at `for`. The parser still checks the body and matches the closing `end`.

## Files

Each test is a source file and its expected result:

- `<name>.figc` (command file) or `<name>.figf` (function file)
- `<name>.expected.json`, in the format of `expected.schema.json`

```json
{
  "doc": "A tab at the start of a line.",
  "mode": "parse",
  "errors": [{ "code": "E1002", "line": 2, "column": 1 }]
}
```

- `mode` says how far the file is processed:
  - `parse`: lexing and parsing only (language.md Sections 2 and 3). Only E1xxx and E2xxx errors can occur. Names are not looked up, so undefined names are fine. Command names come from `spec/commands.json`.
  - `check`: check one document without running it. Use the same diagnostics as the editor without a project index. Keep local declarations and known types. Defer unknown external names. The checker never reads fixture inputs or writes exports.
  - `run`: the file runs in a fresh session with the setup described in its folder. `outputs` lists the files the script writes relative to the project directory. An empty list means no files are written.
- `errors` lists every error that the file must report, in order. An empty list means the file must be accepted with no errors.
- Only the code and the position are compared. Messages may change.
- Positions follow language.md 8: lines and columns start at 1, and columns count code points. `at` in `spec/errors.json` says where each error used in these tests points.
- Use positive integers for positions and nonnegative integers for dimension sizes. JSON numbers such as `20`, `20.0` and `2e1` give the same integer.

### Checking execution results

Use `log` to compare expression results in order. Give one string per result.
Keep the quotes around string values. Leave out the newline that the CLI adds.
For example, `"log": ["3", "\"ok\"", "3"]` expects three results.
An empty list requires no results. Omit `log` to skip the check.
The comparison includes results before the first error.
It excludes help pages and the test report.

A `run` case may include `arrays`, `variables` or both.
Each map lists every expected entry of its kind by absolute path.
An empty object requires none. Omit a map to skip that check.
A null map and duplicate paths are errors.
The CLI compares the state after the last successful statement, even if the next one fails.
For example, a case that loads a table and then fails to export can still check every column.

Here are both fields in a sample expectation.

```json
{
  "arrays": {
    "root.scan.y": {
      "type": "float64",
      "shape": [3],
      "coordinates": [{ "start": 0, "step": 0.5, "unit": "s" }],
      "unit": "V",
      "values": [1, "nan", 3]
    }
  },
  "variables": {
    "root.peak": { "type": "number", "value": 3 },
    "root.label": { "type": "string", "value": "peak" }
  }
}
```

The CLI checks the element type, shape, data unit and every value.
A vector has shape `[length]`. A matrix has shape `[columns, rows]`.
Give one coordinate entry per dimension, starting with x.
Use `null` for an unset axis. An explicit start of 0 and step of 1 count as set.
The data unit and each coordinate unit are separate strings. Use `""` for no unit.
The length of `values` must equal the product of the dimensions.
List samples in row order with x changing fastest.
An error in `values[i]` gives the zero-based index in this flat list.

| Array type | JSON sample |
|---|---|
| `float64` | A binary64 number, or `"nan"`, `"inf"` or `"-inf"` |
| `float32` | The same format. The CLI rounds the binary64 number to binary32 and rejects overflow. |
| `datetime` | A `float64` in seconds since 1970-01-01T00:00:00 |
| `complex128` | A pair of `float64` values, real part first |
| `int8`, `int16`, `int32`, `int64`, `uint8`, `uint16`, `uint32`, `uint64` | A decimal string such as `"-42"` or `"18446744073709551615"`. Use no leading zeros or plus sign. Zero is `"0"`. |
| `string` | A literal string, including `"nan"` or `""`. Use `null` for a missing sample. |

Coordinates and numeric variables use the `float64` format.
The CLI compares floating-point bits, including the sign of zero. Any NaN matches `"nan"`.
Decimal strings preserve every integer even when a JSON reader uses binary64 for numbers.
A variable of type `string` requires a literal string.

## Expressions

Try the [precedence example](expressions/precedence.figc) in an existing project directory.

```sh
mise exec -- cargo run --locked -p figlab-cli -- run tests/lang/expressions/precedence.figc --project .
```

Each expression on its own writes one result to standard output.
Strings use double quotes as in the source. Commas separate samples and a semicolon separates matrix rows.
The example prints `[507, 0.5, 1, 0, nan, inf, -inf]` and then `"a""b!"`.
The test host suppresses the log to keep the report separate.

`let` and `array` replace an existing variable or array of the same kind.
Assignment keeps the destination type, shape and coordinates. It computes all the new values
before writing any of them. The [overlap example](expressions/overlap.figc) uses the same array on both sides.
Numeric operations and coordinate interpolation use binary64.
[Direct slice copies](../../docs/data-store.md#writing-a-numeric-slice)
keep the original storage type and exact sample values.
String slices keep missing samples. Reading a missing string as a scalar or interpolating text gives E4004.
The runner reports E5011 when an operation cannot fit in the compute memory budget.
It parses `for` and reports E5011 at the header before executing any of its body.

## Folders

| Folder | Content |
|---|---|
| `syntax/accept/` | Files that must parse with no errors |
| `syntax/reject/` | Files with exactly one error each, so that the tests do not depend on how a parser recovers after an error |
| [`m2/`](m2/README.md) | The CSV-to-SVG example and execution errors for the M2 runner. All of these files must parse. |
| [`expressions/`](expressions/) | Expression values, definitions, assignments and the state at the first error |

## Byte-exact files

Some files test line endings, a byte order mark, or invalid UTF-8.
`.gitattributes` marks everything in this folder as `-text`, so Git never changes the bytes.
Edit these files with a script, not with an editor that may change line endings.

## Adding a test

1. Write the source file and its `.expected.json` file.
2. If the test is about a rule that language.md does not state clearly, make the rule clear in language.md in the same change.
3. Run `mise run check:lang` and `mise run conformance`.

## Recovery cases

The Rust lexer tests also cover files with several errors (language.md 8).
A bad byte on a comment-only line is reported separately. The line still has no effect on indentation.
If a bad byte, a bare CR or an unclosed string cuts off a loop header, the next line can start the body.
A tab can introduce a continuation during recovery. It gives E1002.

Only an `end` at the opening depth closes a loop.
An unmatched `end` gives E1009. If its indentation also falls between block depths, the line gets E1001 too.
A loop left open at the end of the file gives E1010 at its `for`.
