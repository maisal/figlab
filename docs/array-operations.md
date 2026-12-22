# Arithmetic on numeric arrays

[`figlab_core::shaped`](../crates/figlab-core/src/shaped.rs) evaluates
numeric operators for [language.md 4](language.md#4-expressions).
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
