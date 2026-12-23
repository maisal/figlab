//! Resolve evaluated indices before reading or writing samples (language.md 4.4 and 5.2).

mod axis;

use super::{
    Array, ArrayError, Coordinates, LIMIT, Shape, TooLarge, Value, buffer, copy_axis,
    operators::canonical, same_axis_from,
};
use axis::{Selection, Weight, coordinate};

/// One evaluated selector in source order. Omitted bounds refer to the first
/// or last point. Coordinate names x and y refer to dimensions 1 and 2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Selector {
    /// One zero-based point.
    Point(f64),
    /// Inclusive point indices.
    Points(Option<f64>, Option<f64>),
    /// Named dimension and coordinate to interpolate. Read-only.
    Coordinate(usize, f64),
    /// Named dimension and inclusive coordinate bounds.
    Coordinates(usize, Option<f64>, Option<f64>),
}

/// Failure to read or assign a slice. Dimensions start at 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IndexError {
    /// A single coordinate cannot be assigned, even at an exact point.
    AssignToCoordinate,
    /// The number of selectors differs from the rank.
    Count {
        /// Array rank.
        dimensions: usize,
        /// Number of selectors supplied.
        count: usize,
    },
    /// The coordinate name does not match this dimension.
    WrongDimension {
        /// Dimension at this position.
        expected: usize,
        /// Dimension specified by the coordinate name.
        given: usize,
    },
    /// This dimension has no coordinates.
    MissingCoordinates(usize),
    /// This dimension has nonfinite coordinates.
    InvalidCoordinates(usize),
    /// A point or bound is invalid or lies outside the array.
    OutOfRange {
        /// The affected dimension.
        dimension: usize,
        /// The supplied index or coordinate.
        index: f64,
        /// Number of points along this axis.
        len: usize,
    },
    /// No points on this dimension lie in the coordinate range.
    EmptyCoordinates(usize),
    /// An array of the given shape cannot be assigned to one point.
    ScalarTarget(Shape),
    /// A shape, coordinate, buffer or allocation error.
    Array(ArrayError),
}

impl IndexError {
    /// Language diagnostic for the runner, where one exists.
    pub fn code(self) -> Option<&'static str> {
        Some(match self {
            Self::AssignToCoordinate => "E2003",
            Self::WrongDimension { .. }
            | Self::MissingCoordinates(_)
            | Self::InvalidCoordinates(_) => "E4004",
            Self::Count { .. } => "E4009",
            Self::OutOfRange { .. } => "E5001",
            Self::EmptyCoordinates(_) => "E5002",
            Self::ScalarTarget(_) => "E5003",
            Self::Array(error) => return error.code(),
        })
    }
}

impl From<ArrayError> for IndexError {
    fn from(error: ArrayError) -> Self {
        Self::Array(error)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Slice {
    columns: usize,
    x: Selection,
    y: Selection,
}

impl Slice {
    pub(crate) fn resolve(
        shape: Shape,
        axes: &[Option<Coordinates>],
        selectors: &[Selector],
    ) -> Result<Self, IndexError> {
        let dimensions = shape.dimensions();
        if selectors.len() != dimensions {
            return Err(IndexError::Count {
                dimensions,
                count: selectors.len(),
            });
        }
        if axes.len() != dimensions {
            return Err(ArrayError::InvalidLength.into());
        }
        shape.point_count()?;
        let columns = match shape {
            Shape::Vector(n) => n,
            Shape::Matrix { columns, .. } => columns,
        };
        let x = Selection::resolve(1, columns, axes[0].as_ref(), selectors[0])?;
        let y = match shape {
            Shape::Vector(_) => Selection::point(0),
            Shape::Matrix { rows, .. } => {
                Selection::resolve(2, rows, axes[1].as_ref(), selectors[1])?
            }
        };
        Ok(Self { columns, x, y })
    }

    pub(crate) fn shape(self) -> Option<Shape> {
        match (self.x.keep, self.y.keep) {
            (false, false) => None,
            (true, false) => Some(Shape::Vector(self.x.len)),
            (false, true) => Some(Shape::Vector(self.y.len)),
            (true, true) => Some(Shape::Matrix {
                columns: self.x.len,
                rows: self.y.len,
            }),
        }
    }

    pub(crate) fn interpolates(self) -> bool {
        self.x.weight.is_some() || self.y.weight.is_some()
    }

    // Keep the source order even when the coordinates decrease.
    pub(crate) fn offsets(self) -> impl Iterator<Item = usize> + Clone {
        let rows = if self.x.len == 0 { 0 } else { self.y.len };
        (self.y.first..self.y.first + rows).flat_map(move |row| {
            let start = row * self.columns + self.x.first;
            start..start + self.x.len
        })
    }

    pub(crate) fn axes(
        self,
        axes: &[Option<Coordinates>],
    ) -> impl Iterator<Item = Option<(&Coordinates, f64)>> {
        [self.x, self.y]
            .into_iter()
            .zip(axes)
            .filter(|(s, _)| s.keep)
            .map(|(s, axis)| axis.as_ref().map(|a| (a, coordinate(a, s.first))))
    }

    fn sample(self, values: &[f64], offset: usize) -> f64 {
        // On an exact match, never touch a neighbor (which could be NaN).
        let row = |i: usize| match self.x.weight {
            None => values[i],
            Some(t) => interpolate(values[i], values[i + 1], t),
        };
        match self.y.weight {
            None => row(offset),
            Some(t) => interpolate(row(offset), row(offset + self.columns), t),
        }
    }
}

fn interpolate(first: f64, second: f64, weight: Weight) -> f64 {
    let (a, b, distance, span) = match weight {
        Weight::FromFirst { distance, span } => (first, second, distance, span),
        Weight::FromSecond { distance, span } => (second, first, distance, span),
    };
    let t = distance / span;
    // The difference can overflow when finite endpoints have opposite signs.
    let difference = b - a;
    canonical(
        if t < f64::MIN_POSITIVE && difference.is_finite() && difference.abs() > 1. {
            // The fraction can underflow even when the correction is large.
            let delta = if span >= 1. {
                (difference / span) * distance
            } else {
                (difference * distance) / span
            };
            a + delta
        } else if difference.is_finite() {
            a + t * difference
        } else {
            (1.0 - t) * a + t * b
        },
    )
}

impl Array {
    /// Return an independent value. Ranges keep their dimensions, including
    /// one-point ranges. The budget covers the result and its coordinate units.
    pub fn read(&self, selectors: &[Selector], budget: usize) -> Result<Value, IndexError> {
        let slice = Slice::resolve(self.shape, self.coordinates(), selectors)?;
        let Some(shape) = slice.shape() else {
            let offset = slice.y.first * slice.columns + slice.x.first;
            return Ok(Value::Scalar(slice.sample(&self.values, offset)));
        };
        let mut available = budget.min(LIMIT.checked_sub(self.bytes()).ok_or(TooLarge)?);
        for (axis, _) in slice.axes(self.coordinates()).flatten() {
            available = available.checked_sub(axis.unit.len()).ok_or(TooLarge)?;
        }
        let mut values = buffer(shape.point_count()?, available)?;
        values.extend(
            slice
                .offsets()
                .map(|offset| slice.sample(&self.values, offset)),
        );
        let mut result = Array::new(shape, values)?;
        for (out, axis) in result
            .coordinates_mut()
            .iter_mut()
            .zip(slice.axes(self.coordinates()))
        {
            if let Some((axis, start)) = axis {
                *out = Some(copy_axis(axis, start)?);
            }
        }
        Ok(Value::Array(result))
    }

    /// Assign an already evaluated value to a point or slice. The right side
    /// can be a snapshot from an overlapping read. No metadata changes.
    pub fn assign(&mut self, selectors: &[Selector], rhs: &Value) -> Result<(), IndexError> {
        let writes = assignment(self.shape, self.coordinates(), selectors, rhs)?;
        let rhs_bytes = match rhs {
            Value::Array(a) => a.bytes(),
            Value::Scalar(_) => 0,
        };
        if self.bytes().saturating_add(rhs_bytes) > LIMIT {
            return Err(TooLarge.into());
        }
        for (offset, value) in writes {
            self.values[offset] = value;
        }
        Ok(())
    }
}

/// Check a slice assignment and return (flat destination index, value) pairs.
/// A typed store can check every conversion on a clone of the iterator before
/// writing any samples. Only the evaluated right side is borrowed.
pub fn assignment<'a>(
    shape: Shape,
    axes: &[Option<Coordinates>],
    selectors: &[Selector],
    rhs: &'a Value,
) -> Result<impl Iterator<Item = (usize, f64)> + Clone + use<'a>, IndexError> {
    let source = match rhs {
        Value::Array(a) => Some((a.shape, a.coordinates())),
        Value::Scalar(_) => None,
    };
    Ok(destination(shape, axes, selectors, source)?
        .offsets()
        .enumerate()
        .map(move |(i, offset)| (offset, rhs.at(i))))
}

pub(crate) fn destination(
    shape: Shape,
    axes: &[Option<Coordinates>],
    selectors: &[Selector],
    source: Option<(Shape, &[Option<Coordinates>])>,
) -> Result<Slice, IndexError> {
    if selectors
        .iter()
        .any(|s| matches!(s, Selector::Coordinate(..)))
    {
        return Err(IndexError::AssignToCoordinate);
    }
    let slice = Slice::resolve(shape, axes, selectors)?;
    if let Some((right, coordinates)) = source {
        let left = slice.shape().ok_or(IndexError::ScalarTarget(right))?;
        if left != right {
            return Err(ArrayError::ShapeMismatch { left, right }.into());
        }
        for (i, (a, b)) in slice.axes(axes).zip(coordinates).enumerate() {
            if let (Some((a, start)), Some(b)) = (a, b)
                && !same_axis_from(a, start, b)
            {
                return Err(ArrayError::CoordinateConflict {
                    dimension: i + 1,
                    left: 0,
                    right: 1,
                }
                .into());
            }
        }
    }
    Ok(slice)
}
