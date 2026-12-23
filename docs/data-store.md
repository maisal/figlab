# Data in a session

The CLI and the compute worker use [the same store](../crates/figlab-core/src/store.rs).
The store holds arrays, variables and folders
([spec.md 5](spec.md#5-data-model)). The runner keeps registered sources
separately. A source, a folder and a name inside that folder can all have
the spelling `raw`. Changing folders keeps the registration.

## Names and changes

The current folder starts at `root`. A path such as `scan.w` starts at
the current folder. `root.scan.w` always starts at the root. Save the
absolute path returned by `resolve` in a graph. Lookup checks case.
Creation also checks for names that differ only in case.

The caller chooses the insertion policy.

| Operation | Policy | Existing destination |
| --- | --- | --- |
| `let` or `array` | `Replace` | The same kind can be redefined, including a change of element type or shape. |
| Command | `Reject` by default | An existing name of the same kind gives E3008. |
| Command with `replace=true` | `Replace` | A folder replacement clears its subtree. A column import replaces only the specified arrays. |

A different kind gives E3002. A case conflict gives E3003.
`insert_columns` checks the entire batch before publishing it. Even with
replacement, two columns cannot introduce the same name.
Both insertion methods accept a typed array or a `NumericArray`.
The latter goes through `Array::try_from`, which checks the same shape
and buffer limits as `Array::new`. If labels are present, their count
must match the length of the column. A failed check leaves every
destination in the batch unchanged.

Assignment needs a destination (E3007). A variable keeps its number or
string type. An array keeps its shape, coordinates, labels, data unit
and note. The caller evaluates the right side first.

## Removing and moving entries

`Store::remove` removes an array, a variable or an empty folder.
Removing a nonempty folder needs `recursive=true` (E5009). If the
current folder disappears, the store enters the nearest surviving parent.

`Store::move_entry` takes a destination path, including the new name.
Its parent must exist. Moving a folder moves all its descendants and
their notes. The current folder follows a move. The usual insertion
rules apply at the destination, including the case check for a rename.
Replacing a folder discards its old subtree. If the current folder was in
that subtree, the new folder becomes current (spec.md 5).
Moving an entry onto itself needs `Replace` and leaves it unchanged.

Pass the remaining byte budget after counting all live data. A move
reserves the new current path if needed. It also stages each old key,
new key and new path. The estimate counts the bytes of all three strings
and 24 bytes per string slot on both native and wasm builds. The store
checks the budget and a 2 GB ceiling before preparing the list. A size
or reservation failure gives `FolderError::TooLarge`. Both trees and the
current folder remain unchanged.

The store rejects removal or movement of the root. It also rejects a
move into a descendant or over an ancestor. These safeguards have no
diagnostic code in the language yet. The store checks both paths before
changing either tree. Moving an array keeps its storage and plot view.
Readers can finish using an old view after replacement or removal.
These methods change only the store. They leave graph paths to the caller.

## Stored arrays

[`data::Array`](../crates/figlab-core/src/data.rs) uses the vector and
matrix shapes in [array operations](array-operations.md). Each axis has
optional coordinates and optional point labels. Attribute methods count
axes from zero, with x first. An explicit start of 0 and step of 1 count
as set coordinates. The data unit is independent of the coordinate units.

| Storage | Representation |
| --- | --- |
| Floating point | Binary32 or binary64. NaN marks a missing value. |
| Integer | Signed or unsigned 8, 16, 32 or 64 bits. No missing values. |
| Date-time | Binary64 seconds since 1970-01-01T00:00:00. NaN marks a missing value. |
| Text | UTF-8 strings. An absent value differs from an empty string. |
| Complex | Two binary64 components per sample, real first. Storage only. |

`Store::data` borrows the original buffer. `assign_array` shares a
same-type buffer without converting it. Each write installs a new version,
so later changes to the source leave the destination intact. This also
preserves integers outside the exact range of binary64.
Each stored name counts toward the limit even when two names share samples.
A whole-array assignment reserves any increase in sample storage before
it switches buffers. The destination keeps its own attributes.

`to_numbers` converts a numeric array for an expression. Arithmetic,
interpolation and reading a point into a numeric variable use binary64.
Those operations can round a wide integer. `from_expression`
takes the result buffer and its coordinates. `assign_numbers` checks a
whole numeric result or scalar before writing. An integer destination
rejects fractions, infinities, NaNs and values outside its range (E5005).
Changing float width uses a fixed quiet NaN for a missing value.

Pass the remaining byte budget to conversions that allocate. Account for
other live buffers and transfers first. The store also checks the 2 GB
limit. Numeric assignment counts the reserved sample and coordinate unit
capacities of both arrays, plus the space for the result. Text storage
counts 24 bytes per reserved slot on both native and wasm builds. It adds
the byte capacity of each present string. A failed shape, coordinate,
conversion or allocation check leaves the previous version in place.

## Writing a numeric slice

`Store::assign_slice` takes a path, one evaluated selector per dimension,
an evaluated binary64 value and the remaining allocation budget.
[The indexing rules](array-operations.md#assigning-a-slice) apply to
the stored shape and coordinates. For example, the target `m[1, 2..]`
selects a column starting at row 2. A vector on the right must match the
selected row count. If both y coordinates and the vector's coordinates
are set, the vector starts at the coordinate of row 2.

The store checks every conversion before writing any samples. It checks
a scalar once, even for an empty selection. An empty selection leaves the
plot view intact. For an overlapping assignment, the caller must evaluate
the entire right side before passing it to the store.

A slice can update an exclusively owned buffer in place. A shared buffer,
including one held by a cached plot view, needs space for a complete copy
in the original storage type. If the copy exceeds the budget, the write
fails and the old view stays valid. A successful write keeps every
unselected sample unchanged, including the low bits of 64-bit integers.
It preserves all attributes and invalidates the cached view.

The runner executes indexed assignments. `Array::read_stored` copies a
range in its original storage type and keeps the data unit. A point read
keeps a single sample, without holding a reference to its whole buffer.
A direct copy to a matching destination uses `Store::assign_stored`.
For example, both `raw[0] = raw[1]` and `raw[0..0] = raw[1..1]` preserve
all bits of a 64-bit integer. A coordinate between samples needs
interpolation. An exact match can use the stored point.

Direct copies between signed and unsigned 64-bit arrays use integer
range checks and keep every value from zero through `i64::MAX` exact.
This applies to points, slices and whole arrays. A negative value in
an unsigned destination or a value above `i64::MAX` in a signed one
gives E5005 before the first write.

The [slice tests](../crates/figlab-core/tests/typed_slices.rs) cover
integer, floating-point, date-time and complex copies. Assigning a
numeric expression to text or complex data gives E4004. Strings have
their own path for reading and writing variable-sized samples.

## Plots and the language service

Quick Plot stores text, date-time and numeric columns together. Imported
notes share the original metadata lines. Table reads borrow just the
requested rows. The plot API `Store::array` returns a shared view of a
binary64 or date-time vector. Repeated lookups share the same view.
Cloned arrays and plot views share the samples, axes, labels, data unit
and note. Changing an axis on a shared matrix copies only the other
axis, with a size check before copying its unit.
A changed column gets a new view, so its order check and line selector
are rebuilt. Old views keep the samples alive until the last reader lets go.

`Store::index` gives the language service a snapshot of the current folder,
absolute paths, kinds, types, shapes and coordinate flags. It holds no
sample buffers, variable values, notes or labels
([ADR 0012](adr/0012-data-transfer-between-workers.md)).
The runner exposes the registered names through `Session::sources`.

See [the expression examples](../tests/lang/README.md#expressions) and
[the CSV-to-SVG commands](spec.md#671-csv-to-svg-in-m2) for runnable scripts.
