# Using the Commands panel

Choose **Commands** in the header. You can start with an empty project
or open a table in Quick Plot. Enter an expression such as `2 + 3` and
press Enter. Results appear below the input.

## Command line

- Enter runs a complete command. An open parenthesis, bracket or
  `for` block starts an indented line. Shift+Enter forces a line break.
  The current runner checks loops but returns E5011 on execution.
- Press Ctrl+Space for completion. Use the arrow keys to choose a suggestion
  and Tab to accept it. Press Escape to close the list. Hover over a command,
  option or fit model for the same details as in Help.
- Press Up and Down to browse accepted commands. Moving past the newest
  entry restores the draft. **History** includes Quick Plot actions.
  Filter the list, click the command to edit it, or choose **Rerun**.
  A command with several physical lines is one entry.
- Live checks resolve names against the current project. They show what
  would happen on the next run. For example, a graph name created during
  the last run now exists. Use `replace=true` if you intend to replace it.

## Scripts

Choose **New script** or **Open .figc or .figf**. You can run the whole
script or select a range of commands. Ctrl+Enter or Command+Enter runs
the selection if there is one, otherwise the whole script.
Each command waits for the previous one, including graph updates.
Errors identify the original file, line and column. Earlier commands
stay in effect. **Download script** saves an independent copy.

Graphs created by a script use the single Quick Plot panel. For example,
run these lines from an empty project.

```
array x = [0, 1, 2]
array y = [1, 4, 3]
graph g width=60mm height=45mm replace=true
plot g y vs x replace=true
```

Use **Save SVG** to export the figure, or run `export g "curve.svg"`.
A script export starts a browser download. A `source` command can ask
for read access to a directory in Chrome or Edge. Reconnect saved sources
through **Project** after opening an existing project. **Connect source**
replaces any folder chosen earlier for the same name. Cancelling the
picker gives E5007 at the source name.

Editing data updates the Quick Plot column summaries and bar labels.
Changing a column's length or type turns off the original table controls.
If a change prevents drawing the bars, the panel hides the outdated plot.
The edit stays in history. You can correct the data with another command.

## Functions

Choose **New functions**, open a local `.figf` file, or select a saved
file under **Project functions**. Use **Save functions** to check the
whole set and activate the edited file. A rejected save leaves the previous
definitions and help in place. See [Running project functions](functions.md).

Switching tabs and hiding the panel keep unfinished edits in memory.
A dot marks a modified tab. Saving a file from a different project asks
before replacing an existing file of the same name.
Use **Project** in Chrome or Edge to write the active functions and
[command history](replay.md) to a folder. Download scripts and unfinished
function files separately before reloading the page.
