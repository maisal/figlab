# Arithmetic and indexing on arrays

[`figlab_core::shaped`](../crates/figlab-core/src/shaped.rs) evaluates
numeric operators and indices for [language.md 4](language.md#4-expressions).
It works on binary64 values. The interpreter handles parsing, name lookup
and conversion from storage types. The existing Quick Plot path still uses
`array::NumericArray`.

## Shape and layout

An expression can return a scalar, a vector or a matrix. A one-point vector
and a one-row matrix keep their rank. Only a scalar can expand to match an
array. All arrays in a single operation must agree on every dimension
(E5003). This includes the condition and both arms of an `if`, even if
the condition is constant.

In `load` with `layout=matrix`, dimension 1 is x (columns) and dimension 2
is y (rows). A matrix with three columns and two rows has these layouts.

| Representation | Shape or index |
| --- | --- |
| Language | `zeros(3, 2)`, indexed as `m[x_index, y_index]` |
| Core | `Shape::Matrix { columns: 3, rows: 2 }` |
| Flat sample buffer | `y_index * 3 + x_index` |
| NumPy, C order | Shape `(2, 3)`, indexed as `m[y_index, x_index]` |

The x index changes fastest. The sample order of a C-order NumPy matrix
can stay the same when the axis lengths are given in the opposite order.
The core checks that the shape matches the number of samples.

## Coordinates and numbers

Each dimension takes the first set coordinates in operand order. For `if`,
the order is condition, true arm, false arm. On that dimension any other
set coordinates must agree on start, step and unit (E5004). Signed zeros
compare equal. Two NaNs match even if their signs or payloads differ. The error
identifies the dimension and the two operand positions so the runner can
name them even in a three-way selection. An unset axis
differs from an explicit start of 0 and step of 1. The language function
`values(w)` uses `Array::without_coordinates` to copy the samples and
preserve their shape without any coordinates. The original array stays intact.

Comparisons use IEEE 754 rules. Logical results are 0 or 1. Positive and
negative zero are false. All other numbers, including NaN, pass a nonzero
test. Arithmetic uses the shared math layer for powers. Arithmetic results
that are NaN use one quiet NaN bit pattern on all targets. Copying samples
and selecting an arm of `if` preserve the original bits.

## String operations

The [string operators](../crates/figlab-core/src/data/text/operations.rs)
share the shape and coordinate checks above. A scalar string can appear
on either side. A one-point vector still counts as an array.

```
array labels = ["low", "high", ""]
array tags = if labels == "" then "unknown" else "sample-" + labels
tags += "!"
```

`+` joins strings in operand order. The comparison operators compare
Unicode code points in order, preserving case and spaces. They return
numeric zeros and ones. A number mixed with a string gives E4004.
Use `str` or `num` for explicit scalar conversions.

An absent string differs from `""`. Concatenating a missing string gives
a missing string. As with NaN, only `!=` is true when either operand is
missing. A numeric mask selects each string independently. A missing
string stays missing when its arm is chosen. Both arms must have
compatible shapes and coordinates even if one arm supplies no samples.

Before copying strings, the core checks the coordinate units, 24 bytes
per result slot and the UTF-8 bytes of all resulting strings. Missing
samples use a slot with no text bytes. Two input arrays can share their
samples, axis units or label lists. Each shared buffer counts once.
Changing labels on a copy adds only the new list and its strings. See the
[conformance case](../tests/lang/expressions/text_operators.figc)
for examples with matrices, coordinates and overlapping slices.

## Reading a slice

[`Array::read`](../crates/figlab-core/src/shaped/indexing.rs) takes one
evaluated selector per dimension (E4009). Point indices start at zero.
Both ends of a range count. Omitted ends refer to the first and last
points. The core checks every explicit bound before it reads the samples.
A fractional point index, a nonfinite bound or a bound outside the array
gives E5001. An in-bounds point range with the last index below the first
gives an empty slice. A coordinate range with no matching points gives
E5002.

Each range keeps its dimension, even when it selects just one point.
The selected axis starts at its first selected coordinate and keeps
its step and unit. A single point drops its dimension. For example,
`m[2, ..]` reads the column at x index 2 and keeps the y coordinates.
`m[.., 2]` reads a row and keeps the x coordinates. Selecting one point
on every axis returns a scalar.

The coordinate name must match the dimension. A wrong name, unset
coordinates or nonfinite axis endpoints give E4004. A binary search uses
the same coordinates as [spec.md 5.1](spec.md#51-arrays). On a decreasing
axis, a closed range can give the bounds in numeric or sample order.
The result always follows sample order. For coordinates 8, 6, 4,
`x=4..6` selects 6, 4 and `x=..5` selects 8, 6.

A single coordinate takes the first exact match, even on a constant axis.
Between points the core interpolates linearly from the nearer sample.
On an empty axis an explicit coordinate bound gives E5001. Omitting
both bounds of a coordinate range on that axis gives E5002. For two coordinate points
it interpolates along x first, then y. Exact matches keep their original
bits, including missing values. Interpolated NaNs use the same quiet NaN
as arithmetic.

## Assigning a slice

`Array::assign` takes an already evaluated right side
([language.md 5.2](language.md#52-assignment)). A read returns an independent
value, so overlapping slices use the data from before the assignment.
For `+=` and the other compound assignments, the caller computes the
binary expression on that data first. A single coordinate is always
read-only (E2003), including an exact match.

The right side must be a scalar or match the selected shape (E5003).
A single point accepts only a scalar. Set coordinates must agree with
the selected axes, including the shifted start (E5004). The destination
keeps its shape and coordinates, including unset axes.

The shared `assignment` function checks all selectors, shape and coordinates
before returning the destination indices and values. A typed store can
check every conversion on a copy of the iterator before it writes any
samples. The [indexing tests](../crates/figlab-core/tests/indexing.rs)
show this with a byte buffer. The caller owns conversion errors (E5005)
and any metadata outside the numeric expression array.

## Allocation

The caller supplies the remaining byte budget for the result after
accounting for live data and transfers ([spec.md 13](spec.md#13-non-functional-requirements)).
The core also checks that the operand buffers, copied coordinate units and
result fit within 2,000,000,000 bytes. It counts a repeated reference to
the same operand once. No axis or array can exceed 250,000,000 points,
even if another dimension has length zero. Scalar results allocate no array.

A bad buffer length gives `InvalidLength`. A size overflow, an exceeded
budget or a failed allocation gives `TooLarge`. Neither has a language
error code. The [tests](../crates/figlab-core/tests/shaped.rs) cover these
checks along with shape and coordinate errors.
