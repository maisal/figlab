# Checking commands without running them

Use `figlab check example.figc` to check a script on its own.
Add `--project my-project` to resolve names against a project snapshot.
For a function file, use `figlab check example.figf`.
The CLI sends errors to standard error in physical source order.
To check imports and rendering with real data, use
`figlab run example.figc --project my-project --dry-run`
([language.md 10.2](language.md#102-command-line-tool-figlab)).

Parse a command file with `figlab_lang::parser::parse`, then pass the result
to `figlab_lang::checker::semantic::check`. The [language worker](development.md#23-language-service-in-m4)
uses the same checker through `service::analyze_with_project`.

The parser recognizes command names from [the catalog](../spec/commands.json).
A different first word can start an assignment or expression
([language.md 3.1](language.md#31-notes)). The checker visits each statement
the parser retained. It checks each loop body even for an empty range.

- `Parsed::errors` holds the lexical and syntax diagnostics.
- `semantic::check` includes those diagnostics and returns all errors in physical source order.
  Each has a code, a one-based line and column, and an English message.
  A statement can have several independent errors.
- Neither step opens files, reads samples, or changes the caller's project.
- The lower-level `checker::check_commands` checks the catalog and definition
  names alone. It leaves parser diagnostics in `Parsed::errors`.

## Checks in this pass

| Codes | What is checked |
|---|---|
| E3001–E3003 | Missing names, conflicts between kinds and names that differ only in case |
| E3004 | Reserved words and command names in definitions of variables, arrays and folders, including loop variables and explicit import names |
| E3005–E3008 | Loop variable conflicts and writes, assignment to a missing name and command replacements |
| E4001, E4002, E4006 | Unknown, repeated and missing required options |
| E4003, E4004 | Positional count, `vs`, allowed indices on positional arguments, literal types and list and record element types |
| E4005 | Enum words, named colors, positive finite lengths, integer values and numeric limits |
| E4007, E4008 | `cd` inside a loop and the parent folder argument outside `cd` |
| E4009–E4011 | Array ranks, call arguments and fit model signatures |
| E5003 | Incompatible known shapes in expressions and assignments |
| E5006 | Invalid literal trace names in `as` |

For example, `load "scan.csv" header=3` has two errors. E4006 points to
`load` because `from` is required. E4005 points to `3` because the catalog
allows zero to two header rows. Static checks also cover negated numeric
constants such as `-inf`. A missing `vs` gives one E4004 that describes the
expected argument, even when the value also has the wrong type.

The checker and the runner both require a single bare name when `help`
has an argument. A prefix, path, index or expression gives one E4004
at the start of the argument. For example, `help vs fit` points to `vs`.
The parent folder argument `..` still gives E4008. The runner looks up
the name in the session only after these checks pass.

## Project metadata

Pass `None` when checking a file on its own. External names and user models
may exist. The checker still follows declarations, checks expressions and
rejects known type errors. For example, `let x = zeros(4)` fails in either mode.

Pass `Some(&project)` to resolve names against a snapshot. Build a
`semantic::Project` from a core store index with `Project::from(&index)`.
Use `set_functions` with the checked help catalog. Source and graph maps are
optional. An omitted map defers unknown names. An empty map means no names
are registered. The [language worker](development.md#23-language-service-in-m4)
supplies names, types, dimensions, coordinate flags and function signatures.
It also accepts source names and the trace names of each graph.
It never receives sample buffers.

The CLI opens the project with the same loader as `figlab run`.
It passes the store index, function signatures, source names and graph
and trace names to the checker. It drops the sample buffers before checking.

Successful declarations update a local copy in script order. A load with
explicit names can declare arrays without reading a file. When the file
determines the names, missing children of that folder are unknown. Fit
results include the model parameters, their errors and the derived values.
Only `init`, `bounds` and `fix` name parameters. For example,
`sigma=[1,1]` supplies two weights. A missing input does not hide a bad
model or parameter. A failed command leaves the local copy unchanged.
Checks that need actual data, such as coordinate conflicts, wait for execution.

For grouped and stacked bars the category column is X. For counts it is Y.
The checker requires a string array when the column type is known.
It resolves literal overlay paths against the folder index. It also checks
literal names in `hidden` when the graph's trace names are known.

The checker visits a range or list body once. For `folders` and `arrays`
it resolves each known project member in turn. A loop variable is read-only
and goes out of scope at `end`. A folder variable can receive arrays through
`load ... into=d`. When the collection is known to be empty, the checker
reports errors inside the body and discards its changes at `end`.
The checker never runs a loop.

## Execution

The runner uses `check_arguments` on one parsed command at a time. It shares
the catalog and literal checks and stops at the first error in
[execution order](spec.md#671-csv-to-svg-in-m2). The M2 checks for unsupported
forms still run separately. For example, a missing `vs` before the x argument
of `plot` is a positional mismatch in static checking. M2 execution reports
E5011 for the unsupported form. Static checking never reports E5011.

## Pure functions

Parse each `.figf` file with `FileKind::Function`. Pass the complete set to
[`figlab_lang::functions::check_functions`](../crates/figlab-lang/src/functions.rs)
in a stable file order. The checker collects signatures before checking calls.
A function can call another one later in the file or in a different file.

- A successful check returns a replacement [help catalog](catalog.md).
  The host can install it in one step. On failure, keep the old catalog.
  The error result has one list per file in the order supplied. Each list
  includes parser diagnostics and follows physical source order.
- The catalog checks each signature and its adjacent documentation.
  A legal function name is available to later checks even when its
  comments or arguments contain errors. The checker reports each duplicate
  and still visits all bodies that the parser kept.
- A value reference in a body must name one of its inputs or parameters.
  E3012 points at the first component of any other reference, including
  a path such as `root.scan`. The message names the full path.
  Function calls use a separate lookup.
  For example, the two names in `fn total(sum) = sum(sum)` refer to a
  built-in function and its caller's input.
- E3001 points at an unknown function name. E4010 points at a call to
  a user function with a named argument or a wrong number of arguments.
  Count the inputs and parameters together.
- The checker follows calls in source order. E3011 points at a call that
  returns to a function on the active path, including a direct self-call.

When the language worker inspects one function file, it checks local calls
and uses the indexed signatures for calls to other files. Without a snapshot
it defers a missing function only if another file could define it.
A command or fit model used as a function gives E3001 in both modes.
The worker still checks expressions inside arguments. The same expression
checker visits function bodies and command files. It checks built-in signatures
and known types while leaving the types of formal arguments open.
