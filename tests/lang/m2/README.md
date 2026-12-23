# M2 acceptance test

Use [figure.figc](figure.figc) and the original [UTF-8 CSV](../../import/utf8_bom.csv) on both sides of the comparison.
The input has a byte order mark. Keep the file bytes intact.
The [execution rules](../../../docs/spec.md#671-csv-to-svg-in-m2) cover the command subset and shared graph settings.

Run `mise exec -- cargo test --locked -p figlab-runner -p figlab-cli` from the repository root.
Each test starts with an empty session. The test host reads the original CSV bytes and applies the Rust graph operations.
The CLI tests run the binary without interactive input. They check the SVG bytes, the line and both axis labels.
They also check that errors stop the script before another export can run.
`mise run check:lang` also checks the fixture pairs and expected results against the schema.

The CLI implements `figlab_runner::Host`.
The host checks source directories, reads files, applies graph operations and writes the SVG.
`Session::run` waits for each reply before advancing. A failed request must leave the host unchanged.
The session keeps earlier results and exposes the arrays through `Session::store`.
The runner checks arguments and options against the command table before checking the M2 subset and resolving names (language.md 8).

## Run the script

Build the native CLI and run it from the repository root.
The project directory starts with just one file, `raw/utf8_bom.csv`. No manifest or saved graph is needed.

```sh
mise exec -- cargo build --locked -p figlab-cli
project=$(mktemp -d)
mkdir "$project/raw"
cp tests/import/utf8_bom.csv "$project/raw/"
target/debug/figlab run tests/lang/m2/figure.figc --project "$project"
test -s "$project/fig1.svg"
```

Expect exit status 0, no prompt and just one new file, `fig1.svg`.
Run the same script again. It replaces the SVG. Expect `cmp` to return 0.

```sh
cp "$project/fig1.svg" "$project/first.svg"
target/debug/figlab run tests/lang/m2/figure.figc --project "$project"
cmp "$project/first.svg" "$project/fig1.svg"
```

The two arrays are `root.time` and `root.signal`, each with 20 values.
Check these points in the single trace. The x values must come from the file.

| Index | time | signal |
|---|---:|---:|
| 0 | 0.0 | -0.0055 |
| 15 | 1.5 | 1.0048 |
| 19 | 1.9 | 0.9620 |

## Compare with the browser

1. Open the [published app](https://maisal.github.io/figlab/) in a fresh session. Use a CLI built from the same revision.
2. Drop `tests/import/utf8_bom.csv`. Check the line, linear axes, ticks and labels against the shared figure in spec.md 6.7.1.
3. Save the SVG as `$project/browser.svg`. Open it independently and check that the line and text are present.
4. Compare the files with `cmp "$project/fig1.svg" "$project/browser.svg"`. Expect status 0.
5. Resize the window and download again under a different name. Compare the new file with the CLI output too.

The runner tests check the array values above.
`figlab test tests/lang/m2` checks both arrays in full against
[figure.expected.json](figure.expected.json). It also checks that no variables remain.
Run `mise run figures` to compare with the [reviewed reference SVG](../../figures/m2/README.md).

## Check the failures

Run each remaining script with its own fresh copy of the same input directory.
All scripts must parse. Each failing run must exit with a nonzero status, report the first error in its `.expected.json` file and leave no SVG.

- `missing_directory.figc` tries to register `absent`. The project contains only the `raw` directory.
- `missing_source.figc` and `missing_graph.figc` test name lookup. The input directory exists in both cases.
- `missing_from.figc` omits a required option even though the source is registered.
- `missing_height.figc` uses a valid graph command that needs a default size outside the M2 subset.
- `unsupported_statement.figc` and `unsupported_style.figc` test unsupported loops and plot styles. Update these cases when the runner gains the corresponding features.
