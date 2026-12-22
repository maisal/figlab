# Format command and function files

Use `figlab fmt` to apply the [canonical format](language.md#103-canonical-format) to a script or a function file.

```sh
figlab fmt figure.figc
figlab fmt models.figf --check
```

By default the command replaces the file only when its contents change.
It writes the complete result to a temporary file in the same directory first.
Use a regular file. The command rejects symbolic links and refuses to replace a read-only file.
On Unix it keeps the read, write and execute permission bits.
Before replacement it checks write access, permissions and the original contents again.
On Unix it also checks the device and file number.
Avoid concurrent edits. Another writer can still save between the check and the rename.

With `--check`, the command leaves the file alone.
Exit status 0 means the file is already formatted.
Status 1 means the file needs changes, the parser found errors, or a file operation failed.
Status 2 means an invalid command line or a file extension other than `.figc` or `.figf`.

Both modes use `figlab_lang::format`, which takes a file kind and the source bytes.
It returns formatted UTF-8 text or the parser diagnostics.
A syntax error anywhere in the file leaves the entire file unchanged.
Formatting does not resolve names, read data files or run commands.
This also works for `for` blocks.

## Output

For example, this input has the options in reverse order.

```text
graph fig1 height = 45.00mm width = 60mm
plot fig1 samples . signal vs samples . time color=red style=markers
```

The formatter puts the options in the order from [commands.json](../spec/commands.json).

```text
graph fig1 width=60mm height=45mm
plot fig1 samples.signal vs samples.time style=markers color=red
```

- The order of positional arguments, record fields and named arguments in calls stays the same.
  If a command has an unknown option, all its options stay in source order.
- An option starts on its own continuation line if the statement exceeds 100 characters.
  Indentation counts toward this limit. A continuation adds four spaces.
- An inline comment stays with its preceding token.
  A comment line inside a statement stays with the next token.
  Comments can therefore require breaks even in a short statement.
  Blank lines between statements and `///` help text are preserved.
- Numbers use the shortest spelling that reads back as the same binary64 value.
  An ordinary decimal wins a tie with exponent notation.
  Length units and quoted strings keep their spelling.
- Output uses LF line endings and no byte order mark.
  Each line ends with a newline. An empty file stays empty.
