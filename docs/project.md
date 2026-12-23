# Folder projects

This is format 1 of the [project layout](spec.md#111-layout). The code is in
[figlab-io](../crates/figlab-io/src/project/mod.rs).
It implements the folder format. Browser file pickers and access grants belong to the host.
The single-file `.figz` export is planned for v1.

## Project folders in Chrome

Open a table in Quick Plot. Choose **Project** and **Save project**.
Use an empty folder for the first save. Later saves use the same folder.
Press Command-S on macOS or Ctrl-S on other systems to save.
Use **Save as** to write a copy to another empty folder.
The app asks for write access only when you save.
When the browser lacks a directory picker, Quick Plot still works.

Use **Open project** to replace the current plot. The app checks the folder
in the compute worker before switching. It opens the first saved graph
and keeps the others for the next save. Quick Plot shows compatible vectors
from the current data folder. It also lists saved functions in Help.
Graphs that span multiple tables can be viewed and exported.
Quick Fit needs a single table with one shared X and distinct Y columns.
The worker stores command imports in the same project as the plot.
An import cannot overwrite columns in the active table or inputs to saved graphs.
The active table stays protected when a command changes the current folder.
It can replace other arrays in the same folder with `replace=true`.
When a column changes type, the save backs up and removes the old payload.
Only files listed in the open project can be removed.
Load into a new folder to keep these views usable.
The browser never runs a saved script on open.
Source names are portable. Directory permissions belong to this session only.
Choose **Connect source** to grant read access again. For a Quick Plot source
the worker checks the file name and modification time before accepting it.
A changed source does not replace the stored arrays.

The project codec loads on the first folder action or import command after a drop.
Quick Plot keeps the
original drop in temporary Blob chunks where folder access is available.
The worker uses those exact bytes to move a drop into the project module
on its first save or command import. Later saves reuse that module's arrays.
The worker reads and writes project arrays in chunks of at most 128 KiB.
No project arrays pass through the page.
Saving writes the opened history and the current sequence of accepted commands to `history.figc`.
[Undo and Redo](replay.md#undo-and-redo) change the sequence in memory.
Save again to replace the previous sequence on disk. Reopening starts a new undo stack.
The [recording](replay.md) includes import settings, graph and view edits,
the last accepted fit in each group and successful SVG exports.
Opening restores the saved result folders and draws the curve without running a fit.
Use **Clear saved fit** to remove the curve and keep the result folder.
A failed save keeps the pending commands for a retry.

## Opening a project

The root of a project is a directory such as `run.figlab`.
Read its `manifest.json` first. All JSON is UTF-8.
The writer indents by two spaces and adds a final LF.
The reader rejects unknown fields and requires each listed file.

```json
{
  "kind": "figlab",
  "formatVersion": 1,
  "revision": 1,
  "appVersion": "0.2.0",
  "createdMs": 1700000000000,
  "modifiedMs": 1700000001000,
  "current": "root.scan",
  "graphs": ["fig1"],
  "procedures": ["line fit.figf"]
}
```

- `formatVersion` is independent of the app version. This first format has no older versions to convert. Reject other versions before loading any data.
- `revision` is a positive integer for a committed save. The host sets the nonempty app version and both times in UTC milliseconds since the Unix epoch. The modification time must be at least the creation time.
- `current` is an existing absolute folder path. Check each local data name before joining paths. The command language rules for reserved names and case conflicts apply.
- `graphs` lists IDs in model order. Each `graphs/<id>.json` holds one [graph](spec.md#81-graph-model-and-commands). Check the ID and the absolute paths of its traces. View state stays with the renderer.
- `procedures` lists single file names under `procedures/`. Keep the original UTF-8 bytes. Check all function definitions together. Reject names with a leading dot, a missing `.figf` suffix, a control character, or any of `/ \ : * ? " < > |`.
- Reject duplicate names including case variants within each list. Reject reserved Windows device names for file and folder components. Never use a string from the manifest directly as a path.
- `sources.json` is a JSON array of registered names, such as `["raw"]`. The host supplies any folder handles and permissions separately.
- `history.figc` contains canonical command text. Opening a project checks this file without running any commands.

Trace inputs must be one-dimensional. A numeric plot column holds binary64 numbers or dates.
Lines need two numeric plot columns of equal length.
Grouped and stacked bars pair a string X with a numeric Y of the same length.
Both paths refer to the same input for category counts (strings) and histograms (numbers).

## Data

The directory `data/` corresponds to `root`. Every directory in the data tree has a `_folder.json`, including empty folders.
The store lists the immediate children in name order.
Folder names lead to another directory. Variables have their own note.
An array entry says whether to open a JSON payload or a NumPy file.

```json
{
  "kind": "folder",
  "note": "run log",
  "children": [
    {"kind": "folder", "name": "empty"},
    {"kind": "array", "name": "grid", "text": false},
    {"kind": "number", "name": "k", "value": -0.0, "note": "keep sign"},
    {"kind": "array", "name": "labels", "text": true},
    {"kind": "text", "name": "title", "value": "sample", "note": ""}
  ]
}
```

For a numeric array, `grid.npy` stores the samples and `grid.json` stores their metadata.
For a string array, `labels.json` holds a flat array of strings and `null` for missing values.
An empty string is a value. Its metadata is in `labels.meta.json`.
Both use the same sidecar fields.

```json
{
  "kind": "array",
  "type": "uint64",
  "shape": [3, 2],
  "coordinates": [null, {"kind": "linear", "start": 0.125, "step": -0.375, "unit": "s"}],
  "labels": [["low", "mid", "high"], null],
  "unit": "counts",
  "note": "scan.csv",
  "preamble": ["header", "extra"]
}
```

- A vector has shape `[length]`. A matrix has shape `[columns, rows]`, with x varying fastest. Its NumPy header gives the dimensions in NumPy order, `(rows, columns)`.
- Each dimension has one coordinate entry and one label entry. Use `null` for unset entries. An explicit label list has one string per position. Keep the note separate from imported preamble lines.
- Types are `int8`, `int16`, `int32`, `int64`, `uint8`, `uint16`, `uint32`, `uint64`, `float32`, `float64`, `complex128`, `datetime` and `string`.
- NumPy uses little-endian C order. Dates use binary64 seconds. Check the shape, storage type and byte count against the sidecar. Preserve exact sample bits, including missing dates and signed zero.
- JSON stores finite binary64 values as numbers. For infinity and NaN, write `bits:` followed by the 16 hexadecimal digits of the binary64 bit pattern.

## Saving and recovery

`Project::read` builds a fresh snapshot from a `Folder`. Publish it only on success.
The shared codec charges the store values, procedures and history against the 2 GB data budget.
Opening and saving use the same [procedure memory estimate](functions.md#saving-and-switching-projects)
as the runner. This includes space to parse every function file together.
It limits each encoded JSON metadata file to 2 GB, including escapes and the final LF.
It checks the decoded UTF-8 size of string samples as it reads them.
It decodes numeric data directly into the destination array.
`Project::stage` writes through a `Stage` supplied by the host. Discard an incomplete stage.
The compute worker can keep the samples local and use bounded buffers for numerical files.
The host must reject links and paths outside the selected folder.

The native functions `open` and `save` require exclusive access to the directory during the call.
A save compares file contents in chunks. Identical files keep their original directory entries.
Unrelated files are ignored. A collision with an unrelated file stops the save.
On a case-insensitive volume, a change in spelling can refer to an existing file.
Accept it only if both paths resolve to the same tracked entry.
Back up the old spelling first and check that the new destination is free.
Before installation, check the spelling of every parent directory.
Reject an existing directory with a different spelling unless the save is renaming that tracked folder.
After backing up removed files, remove empty data folders from the bottom up.
Keep untracked directories, folders with other files and folders awaiting a rename.

1. Create a private `.figlab-save/` directory. Stage changed files under `next/`. A save with no changes keeps the same revision.
2. Move replaced and removed files to `.figlab-save/<old revision>/` before installing their replacements.
3. Rename the new manifest into place last. This single step commits the new revision.
4. Remove the private directory.

If a save stops during installation, `open` reads the backup for the committed revision wherever one exists.
Browser saves require the same exclusive access as native saves.
The browser checks the open files for external changes before writing.
It copies the previous versions to the recovery area before replacing any file.
An empty `.figlab-save/preparing` marker means the backup copy is still in progress.
While that marker exists both readers use the originals.
Closing the new manifest commits the revision.
After the manifest switch, the old backups no longer match that revision.
An interrupted first save has no manifest and cannot be opened.
A pending recovery directory blocks further saves to that folder.
Open the last complete snapshot and save it to another folder.
This protocol covers interrupted writes under exclusive access. It makes no guarantee about power loss or concurrent edits.

## Verification

Run `mise run project` to save, reopen and resave the [shared sample](../crates/figlab-io/examples/project_fixture/mod.rs)
on native and wasm. The test compares all paths and bytes across both targets.
The in-memory test host copies those files only for verification.
Run `cargo test -p figlab-io` for format errors, interrupted saves and unchanged file checks.
After `mise run check`, run `mise exec -- node web/e2e/project.mjs` with Chrome.
The test uses the production workers and real file handles in a private browser folder.
It substitutes the picker so it can select test folders, cancel and deny access.
It compares the native fixture after Save As and checks recovery and source changes.
