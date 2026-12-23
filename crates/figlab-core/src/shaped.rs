//! Numeric expressions on scalars, vectors and matrices (language.md 4).
//!
//! The budget argument is the space left for the result, in bytes. The
//! caller accounts for other live data. We also check that the operands
//! and result together fit the 2 GB limit in spec.md 13.

mod indexing;
mod operators;

use crate::array::Coordinates;
pub use indexing::{IndexError, Selector, assignment};
pub(crate) use indexing::{Slice, destination};
pub(crate) use operators::canonical;
pub use operators::{Binary, Unary};

const LIMIT: usize = 2_000_000_000;

/// A vector or a matrix with x varying fastest. A one-row matrix still
/// has two dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Number of points along x.
    Vector(usize),
    /// One contiguous run of x values per row.
    Matrix {
        /// Extent along x (dimension 1).
        columns: usize,
        /// Extent along y (dimension 2).
        rows: usize,
    },
}

impl Shape {
    /// Number of axes, including axes of length zero or one.
    pub fn dimensions(self) -> usize {
        match self {
            Self::Vector(_) => 1,
            Self::Matrix { .. } => 2,
        }
    }

    /// Number of samples. Reject sizes beyond the common native and wasm limit.
    pub fn point_count(self) -> Result<usize, ArrayError> {
        let (columns, rows) = match self {
            Self::Vector(n) => (n, 1),
            Self::Matrix { columns, rows } => (columns, rows),
        };
        // Bound even the nonempty dimension of a zero-sized matrix.
        let max = LIMIT / size_of::<f64>();
        if columns > max || rows > max {
            return Err(TooLarge);
        }
        columns
            .checked_mul(rows)
            .filter(|&n| n <= max)
            .ok_or(TooLarge)
    }
}

/// Failure before producing an array. The runner supplies names and positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayError {
    /// Input data length does not match the declared shape.
    InvalidLength,
    /// Two arrays differ in rank or in an axis length.
    ShapeMismatch {
        /// First array's shape.
        left: Shape,
        /// Incompatible shape.
        right: Shape,
    },
    /// Two arrays have different coordinates on the same dimension.
    CoordinateConflict {
        /// Dimension starting at 1.
        dimension: usize,
        /// Zero-based position of the first operand with these coordinates.
        left: usize,
        /// Zero-based position of the operand that disagrees.
        right: usize,
    },
    /// The operation exceeds its byte budget or could not allocate the result.
    TooLarge,
}

use ArrayError::TooLarge;

impl ArrayError {
    /// The language diagnostic, when the error describes an expression.
    pub fn code(self) -> Option<&'static str> {
        match self {
            Self::ShapeMismatch { .. } => Some("E5003"),
            Self::CoordinateConflict { .. } => Some("E5004"),
            Self::InvalidLength | Self::TooLarge => None,
        }
    }
}

/// A numeric expression array. The shape and sample count cannot change.
#[derive(Debug, PartialEq)]
pub struct Array {
    shape: Shape,
    values: Vec<f64>,
    coordinates: [Option<Coordinates>; 2],
}

impl Array {
    /// Take ownership of samples in x-fastest order. Coordinates start unset.
    pub fn new(shape: Shape, values: Vec<f64>) -> Result<Self, ArrayError> {
        if shape.point_count()? != values.len() {
            return Err(ArrayError::InvalidLength);
        }
        if values.capacity() > LIMIT / size_of::<f64>() {
            return Err(TooLarge);
        }
        Ok(Self {
            shape,
            values,
            coordinates: [None, None],
        })
    }

    /// Construct a constant array for `zeros` or `fill`, without coordinates.
    pub fn filled(shape: Shape, value: f64, budget: usize) -> Result<Self, ArrayError> {
        let count = shape.point_count()?;
        let mut values = buffer(count, budget)?;
        values.resize(count, value);
        Self::new(shape, values)
    }

    /// The dimensions in source order.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// All the values in x-fastest order.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Take the sample buffer without copying.
    pub fn into_values(self) -> Vec<f64> {
        self.values
    }

    /// One optional coordinate system per dimension, starting with x.
    pub fn coordinates(&self) -> &[Option<Coordinates>] {
        &self.coordinates[..self.shape.dimensions()]
    }

    /// Set or clear the coordinates of existing dimensions.
    pub fn coordinates_mut(&mut self) -> &mut [Option<Coordinates>] {
        &mut self.coordinates[..self.shape.dimensions()]
    }

    /// The language function `values(w)`. Keep the shape and copy each
    /// sample unchanged, including the bits of missing values.
    pub fn without_coordinates(&self, budget: usize) -> Result<Self, ArrayError> {
        let available = budget.min(LIMIT.checked_sub(self.bytes()).ok_or(TooLarge)?);
        let mut values = buffer(self.values.len(), available)?;
        values.extend_from_slice(&self.values);
        Self::new(self.shape, values)
    }

    pub(crate) fn bytes(&self) -> usize {
        self.coordinates()
            .iter()
            .flatten()
            .fold(self.values.capacity() * size_of::<f64>(), |bytes, axis| {
                bytes.saturating_add(axis.unit.capacity())
            })
    }
}

fn buffer(count: usize, budget: usize) -> Result<Vec<f64>, ArrayError> {
    if count > budget / size_of::<f64>() {
        return Err(TooLarge);
    }
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| TooLarge)?;
    Ok(values)
}

/// A binary64 scalar or array. Only a scalar can expand to another shape.
#[derive(Debug, PartialEq)]
pub enum Value {
    /// A scalar, independent of any shape or coordinates.
    Scalar(f64),
    /// A vector or a matrix.
    Array(Array),
}

impl Value {
    /// Evaluate a numeric unary expression.
    pub fn unary(&self, op: Unary, budget: usize) -> Result<Self, ArrayError> {
        evaluate([self], budget, |[v]| op.apply(v))
    }

    /// Evaluate `self op right` at each point, keeping the operand order.
    pub fn binary(&self, op: Binary, right: &Self, budget: usize) -> Result<Self, ArrayError> {
        evaluate([self, right], budget, |[a, b]| op.apply(a, b))
    }

    /// Evaluate `if self then yes else no`. Both arms participate in
    /// shape and coordinate checks even when the condition is scalar.
    pub fn select(&self, yes: &Self, no: &Self, budget: usize) -> Result<Self, ArrayError> {
        evaluate([self, yes, no], budget, |[condition, a, b]| {
            if condition != 0.0 { a } else { b }
        })
    }

    pub(crate) fn at(&self, index: usize) -> f64 {
        match self {
            Self::Scalar(x) => *x,
            Self::Array(a) => a.values[index],
        }
    }
}

// Signed zero and platform-specific NaN payloads do not distinguish axes.
pub(crate) fn same_axis(a: &Coordinates, b: &Coordinates) -> bool {
    same_axis_from(a, a.start, b)
}

fn same_axis_from(a: &Coordinates, start: f64, b: &Coordinates) -> bool {
    let same = |x: f64, y: f64| x == y || (x.is_nan() && y.is_nan());
    same(start, b.start) && same(a.step, b.step) && a.unit == b.unit
}

fn copy_axis(axis: &Coordinates, start: f64) -> Result<Coordinates, ArrayError> {
    let mut unit = String::new();
    unit.try_reserve_exact(axis.unit.len())
        .map_err(|_| TooLarge)?;
    unit.push_str(&axis.unit);
    Ok(Coordinates {
        start,
        step: axis.step,
        unit,
    })
}

pub(crate) struct Layout {
    pub shape: Shape,
    pub axes: [Option<Coordinates>; 2],
}

pub(crate) type Operand<'a> = Option<(Shape, &'a [Option<Coordinates>])>;

// Text and numeric expressions have the same shape and axis rules.
// Keep scalar positions in the input list for coordinate diagnostics.
pub(crate) fn layout<const N: usize>(
    inputs: [Operand<'_>; N],
    available: &mut usize,
) -> Result<Option<Layout>, ArrayError> {
    let mut shape = None;
    for (right, _) in inputs.into_iter().flatten() {
        if let Some(left) = shape
            && left != right
        {
            return Err(ArrayError::ShapeMismatch { left, right });
        }
        shape = Some(right);
    }
    let Some(shape) = shape else {
        return Ok(None);
    };

    let mut axes = [None, None];
    for (right, input) in inputs.into_iter().enumerate() {
        let Some((_, coordinates)) = input else {
            continue;
        };
        for (i, axis) in coordinates.iter().enumerate() {
            let Some(axis) = axis else { continue };
            match axes[i] {
                Some((left, old)) if !same_axis(old, axis) => {
                    return Err(ArrayError::CoordinateConflict {
                        dimension: i + 1,
                        left,
                        right,
                    });
                }
                None => axes[i] = Some((right, axis)),
                _ => {}
            }
        }
    }

    for (_, axis) in axes.iter().flatten() {
        *available = available.checked_sub(axis.unit.len()).ok_or(TooLarge)?;
    }
    let mut result = Layout {
        shape,
        axes: [None, None],
    };
    for (out, axis) in result.axes.iter_mut().zip(axes) {
        if let Some((_, axis)) = axis {
            *out = Some(copy_axis(axis, axis.start)?);
        }
    }
    Ok(Some(result))
}

// Scalars are read directly, without filling a temporary array.
fn evaluate<const N: usize>(
    inputs: [&Value; N],
    budget: usize,
    apply: impl Fn([f64; N]) -> f64,
) -> Result<Value, ArrayError> {
    let mut available = LIMIT;
    for (i, input) in inputs.iter().enumerate() {
        let Value::Array(a) = input else { continue };
        // A repeated operand has only one sample buffer.
        if !inputs[..i]
            .iter()
            .any(|earlier| std::ptr::eq(*earlier, *input))
        {
            available = available.checked_sub(a.bytes()).ok_or(TooLarge)?;
        }
    }
    available = available.min(budget);
    let metadata = inputs.map(|v| match v {
        Value::Scalar(_) => None,
        Value::Array(a) => Some((a.shape(), a.coordinates())),
    });
    let Some(Layout { shape, axes }) = layout(metadata, &mut available)? else {
        return Ok(Value::Scalar(apply(inputs.map(|input| input.at(0)))));
    };
    let count = shape.point_count()?;
    let mut values = buffer(count, available)?;
    values.extend((0..count).map(|i| apply(inputs.map(|input| input.at(i)))));
    let mut result = Array::new(shape, values)?;
    result.coordinates = axes;
    Ok(Value::Array(result))
}
