# Checking commands without running them

Parse a command file with `figlab_lang::parser::parse`, then pass the result
to `figlab_lang::checker::check_commands`. The [language worker](development.md#23-language-service-in-m4) uses this step.
The same checks will be available through `figlab check`.

The parser recognizes command names from [the catalog](../spec/commands.json).
A different first word can start an assignment or expression
([language.md 3.1](language.md#31-notes)). The checker visits each statement
the parser retained. It checks each loop body once, even for an empty range.

- `Parsed::errors` holds the lexical and syntax diagnostics.
- `check_commands` returns the semantic errors in physical source order.
  Each has a code, a one-based line and column, and an English message.
  A statement can have several independent errors.
- Neither step opens files, reads arrays, or changes a project.

## Checks in this pass

| Codes | What is checked |
|---|---|
| E3004 | Reserved words and command names in definitions of variables, arrays and folders, including loop variables and explicit import names |
| E4001, E4002, E4006 | Unknown, repeated and missing required options |
| E4003, E4004 | Positional count, `vs`, allowed indices on positional arguments, literal types and list and record element types |
| E4005 | Enum words, named colors, positive finite lengths, integer values and numeric limits |
| E4007, E4008 | `cd` inside a loop and the parent folder argument outside `cd` |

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

A clean result leaves further checks for later passes. These include name
resolution, expression types, array dimensions, fit parameter names and
constraints between options. A reference to an unknown project array or user
model can pass this step.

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
and defers a missing function only if another file could define it.
A command or fit model used as a function gives E3001 in both modes.
The worker still checks every expression inside the arguments. Checking built-in argument types
and counts, inferring expression types and running functions remain separate
work.
