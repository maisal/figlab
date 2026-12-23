# Running project functions

Place UTF-8 function files directly in the project's `procedures/` folder.
Run `figlab run example.figc --project my-project` from the directory
containing the script. The script and the project can be in different places.
Use `figlab check example.figc --project my-project` to check the script without running it.

Both commands load the functions listed in the [project manifest](project.md).
This excludes unrelated files and changes left by an interrupted save.
Without a manifest the CLI reads `my-project/procedures/*.figf` directly.
If that folder is absent, the session starts with no user functions.

For example, save this as `my-project/procedures/background.figf`.

```figf
/// Linear background
/// a: intercept
/// b: slope
fn linbg(x | a, b) = a + b*x
fn corrected(y, x | a, b) = y - linbg(x, a, b)
```

Use both functions in `example.figc`.

```figc
help linbg
linbg(2, 1, 3)
corrected([7, 11], [1, 2], 1, 3)
```

The script prints the signature and comments, then `7` and `[3, 4]`.
You can move either definition to another `.figf` file. The
[checker](checker.md#pure-functions) checks the whole set before the
[runner](../crates/figlab-runner/src/eval.rs) uses it.

## Calls and errors

- Pass the inputs followed by the parameters. Named arguments and the
  wrong number of arguments give E4010 at the function name. Each argument
  must be a number or an array. A string scalar gives E4004.
- The runner evaluates each argument once in the caller's scope. Inside
  a body, names refer only to that call's inputs and parameters. Operations
  use the same [shape and coordinate rules](array-operations.md) as in scripts.
  Nested calls use an explicit stack. A shared array keeps its original
  sample buffer.
- A runtime error points at the expression that failed. Inside a function,
  the location includes the function file, even across nested calls.
  The failed statement makes no change to the store.
- Using a project function as a fit model is planned for v1.

## Saving and switching projects

After a save, pass the complete set of file names and original bytes to
[`Session::replace_functions`](../crates/figlab-runner/src/functions.rs).
Use a single file name ending in `.figf` for each key. Names must be unique
even when compared in lowercase. Use the [project file name rules](project.md),
including the ban on reserved device names such as `CON.figf`.
A successful check replaces the callable
definitions and [help](catalog.md) together. An empty set removes them.
On failure, the previous set stays active. The error lists diagnostics by
file and physical position.

The CLI and worker check the estimated memory for the whole set before
reading any file. A dense expression can need a token and a syntax tree
node for each byte. The current implementation allows 512 bytes per source
byte plus 4,096 bytes per file for reading, parsing and checking. With an
empty session, the 2 GB budget allows one file of up to 3,906,242 bytes.
This estimate can change as the parser evolves.

The live store, the active Quick Plot data and the previous set of functions
reduce the available space during a save. A file that changes size or a
save that exceeds the budget gives E5007 and keeps the previous definitions.
The runner reserves the same estimate when parsing the saved functions
for each script. If the data has grown too large, the script stops with
E5011 before evaluating any statement.

The [compute bridge](../web/src/bridge.ts) exposes the same operation as
`replaceFunctions(files)` for an array of `File` objects. On success, include
the returned entries in the next [editor index](development.md#23-language-service-in-m4).
On failure, keep the previous index. Completion and hover receive the
ordered signature and plain text help. The [editor](editor.md) can request
the checked source text from the compute worker. Only the current
document and the name index go to the language worker.
