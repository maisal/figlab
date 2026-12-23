# Numeric NumPy files

`figlab_io::npy` reads and writes one numeric array in a `.npy` file.
It implements the file layer for [import](spec.md#10-import) and
[project data](spec.md#11-project-storage-format).
The CLI and browser command runner share the same `load` reader.
Use `format=npy` to read a NumPy array without the usual extension.
Notes, coordinates, units and dimension labels belong in the project JSON
([ADR 0003](adr/0003-storage-format.md)).

## Supported files

The reader accepts [NPY versions 1.0, 2.0 and 3.0](https://numpy.org/doc/stable/reference/generated/numpy.lib.format.html).
The writer emits version 1.0 with a 64-byte aligned data offset.
The reader also accepts the [original 16-byte alignment](https://numpy.org/neps/nep-0001-npy-format.html).

| Type | Descriptor written |
| --- | --- |
| Signed integers | `\|i1`, `<i2`, `<i4`, `<i8` |
| Unsigned integers | `\|u1`, `<u2`, `<u4`, `<u8` |
| Floating point | `<f4`, `<f8` |
| Complex | `<c16` (real and imaginary parts in that order) |

- Read explicit little-endian (`<`) and big-endian (`>`) values.
  A one-byte integer can also use `|`.
  The decoded buffer and the writer use little-endian bytes.
  Each component of a complex value keeps its own bits.
  No conversion through floating point occurs, even for NaNs and 64-bit integers.
- A vector has shape `(n,)`. A matrix has shape `(rows, columns)`.
  The column index is x (dimension 1 in figlab). The row index is y (dimension 2).
  For example, shape `(3, 2)` has two columns and three rows.
  Empty axes and axes of length one keep their positions.
- The reader accepts C and Fortran order. It places incoming elements directly
  in C order, so consecutive columns of a row are adjacent in memory.
  The writer uses the same order.
- The header parser accepts the three standard keys in any order.
  It reads quoted descriptors, a Boolean and a tuple of unsigned decimal dimensions.
  It does not evaluate Python expressions or read pickles.
  Scalars, higher ranks, object arrays, strings, records and other dtypes are rejected.
  Project string arrays use JSON.

## Memory and errors

Pass the file length and the remaining payload budget to `npy::read`.
The command runner reserves space for the file, normalized bytes and typed array.
The compute worker reads slices into its reserved input and keeps the result private until commit.
For incremental decoding, pass the first 10,012 bytes (or the whole file if smaller)
to `Decoder::new` with the same arguments. This covers the 12-byte prefix
and a header of up to 10,000 bytes, the default cap in
[`numpy.load`](https://numpy.org/doc/stable/reference/generated/numpy.load.html).
Read slices starting at `data_offset()`. Pass each slice to `write_all` in order.
A slice can end partway through an element.

The decoder checks the type, shape, size calculation and file length before allocating
one output buffer. Each dimension and the payload in bytes have an upper bound of
2,000,000,000. A decimal dimension above this limit gives a memory limit
error even when it exceeds the host integer width.
The caller must budget separately for input slices, header space,
other arrays and transfers ([ADR 0012](adr/0012-data-transfer-between-workers.md)).
Only `finish` returns the decoded array. A short payload or extra data is an error.
Drop the decoder to cancel.

`npy::write` takes a borrowed slice of the array bytes.
It validates the shape and byte count before writing the header.
It writes at most 64 KiB at a time without building another array.
The host reports file and format errors as E5007 with the file name.
It publishes the result only after a successful read or write.

## Tests

Run `mise exec rust -- cargo test --locked -p figlab-io --test npy`.
The [tests](../crates/figlab-io/tests/npy.rs) include bytes from NumPy 1.23.5.
They check the complete output for a vector and read a big-endian Fortran matrix
with each chunk size from one byte to the full payload.
Other cases cover exact bits, malformed headers, file lengths and allocation limits.
