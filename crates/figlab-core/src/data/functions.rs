//! Built-ins that operate directly on stored arrays.

use super::{Array, LIMIT, Samples, TEXT_SLOT, WriteError, reserve};
use crate::{
    aggregate::{self, AggregateError},
    array::Coordinates,
    shaped::{ArrayError, ArrayError::TooLarge, IndexError, Shape, canonical},
};
use std::sync::Arc;

fn copy_text(text: &str) -> Result<String, ArrayError> {
    let mut out = String::new();
    out.try_reserve_exact(text.len()).map_err(|_| TooLarge)?;
    out.push_str(text);
    Ok(out)
}

pub(super) fn repeat_text(
    values: &[Option<String>],
    n: usize,
    budget: usize,
) -> Result<Samples, ArrayError> {
    let bytes = values
        .iter()
        .flatten()
        .fold(0usize, |n, s| n.saturating_add(s.len()));
    let copies = n.checked_div(values.len()).unwrap_or(0);
    if n.saturating_mul(TEXT_SLOT)
        .saturating_add(copies.saturating_mul(bytes))
        > budget
    {
        return Err(TooLarge);
    }
    let mut out = reserve(n, budget)?;
    for _ in 0..copies {
        for value in values {
            out.push(value.as_deref().map(copy_text).transpose()?);
        }
    }
    Ok(Samples::Text(out))
}

impl Array {
    fn available(&self, budget: usize) -> Result<usize, ArrayError> {
        Ok(budget.min(LIMIT.checked_sub(self.bytes()).ok_or(TooLarge)?))
    }

    /// Create a vector whose samples and coordinates have the same unit and values.
    pub fn ramp(n: usize, axis: Coordinates, budget: usize) -> Result<Self, ArrayError> {
        let shape = Shape::Vector(n);
        shape.point_count()?;
        let available = budget
            .min(LIMIT)
            .checked_sub(axis.unit.capacity())
            .and_then(|n| n.checked_sub(axis.unit.len()))
            .ok_or(TooLarge)?;
        let mut samples = reserve(n, available)?;
        samples.extend((0..n).map(|i| axis.at(i)));
        let mut result = Self::new(shape, Samples::Float64(samples))?;
        result.set_unit(copy_text(&axis.unit)?);
        result.coordinates = Arc::new([Some(axis), None]);
        Ok(result)
    }

    /// Repeat the same vector along y. Keep x coordinates, labels and storage type.
    pub fn repeat(&self, rows: usize, budget: usize) -> Result<Self, WriteError> {
        let Shape::Vector(columns) = self.shape else {
            return Err(WriteError::TypeMismatch);
        };
        let shape = Shape::Matrix { columns, rows };
        let n = shape.point_count()?;
        let samples = self.samples.repeated(n, self.available(budget)?)?;
        let mut result = Self::new(shape, samples)?;
        result.unit = self.unit.clone();
        result.coordinates = self.coordinates.clone();
        result.labels[0] = self.labels[0].clone();
        Ok(result)
    }

    /// Share immutable samples and labels but discard all coordinates.
    pub fn without_coordinates(&self) -> Self {
        let mut result = self.clone();
        result.coordinates = Arc::new([None, None]);
        result.column.take();
        result
    }

    /// Read x indices (`None`) or the coordinates of the given zero-based axis.
    pub fn axis_values(&self, axis: Option<usize>, budget: usize) -> Result<Self, WriteError> {
        let coord = axis
            .map(|i| {
                self.coordinates()
                    .get(i)
                    .ok_or(WriteError::Dimension)?
                    .as_ref()
                    .ok_or(WriteError::Index(IndexError::MissingCoordinates(i + 1)))
            })
            .transpose()?;
        let columns = match self.shape {
            Shape::Vector(n) | Shape::Matrix { columns: n, .. } => n,
        };
        let unit = coord.map_or("", |axis| axis.unit.as_str());
        let available = self
            .available(budget)?
            .checked_sub(unit.len())
            .ok_or(TooLarge)?;
        let n = self.samples.len();
        let mut samples = reserve(n, available)?;
        samples.extend((0..n).map(|i| {
            let point = if axis == Some(1) {
                i / columns
            } else {
                i % columns
            };
            coord.map_or(point as f64, |axis| axis.at(point))
        }));
        let mut result = Self::new(self.shape, Samples::Float64(samples))?;
        result.coordinates = self.coordinates.clone();
        result.labels = self.labels.clone();
        result.set_unit(copy_text(unit)?);
        Ok(result)
    }

    /// Apply a scalar function once per sample. Preserve coordinates and labels.
    pub fn map_numbers(
        &self,
        function: crate::math::Function,
        budget: usize,
    ) -> Result<Self, WriteError> {
        if matches!(self.samples(), Samples::Text(_) | Samples::Complex128(_)) {
            return Err(WriteError::TypeMismatch);
        }
        let mut samples = reserve(self.samples.len(), self.available(budget)?)?;
        self.for_each_number(|x| samples.push(function.apply(x)))?;
        let mut result = Self::new(self.shape, Samples::Float64(samples))?;
        result.coordinates = self.coordinates.clone();
        result.labels = self.labels.clone();
        Ok(result)
    }

    /// Add all nonmissing values in index order, with x advancing first.
    pub fn sum(&self) -> Result<f64, WriteError> {
        let mut sum = 0.0;
        self.for_each_number(|x| {
            if !x.is_nan() {
                sum += x;
            }
        })?;
        Ok(canonical(sum))
    }

    /// Return the first largest value, or NaN when all values are missing.
    pub fn max(&self) -> Result<f64, WriteError> {
        let mut max = f64::NAN;
        self.for_each_number(|x| {
            if !x.is_nan() && (max.is_nan() || x > max) {
                max = x;
            }
        })?;
        Ok(max)
    }

    /// Count exact strings across all dimensions in x-fastest order.
    pub fn count(&self, budget: usize) -> Result<Self, AggregateError> {
        let Samples::Text(values) = self.samples() else {
            return Err(AggregateError::TypeMismatch);
        };
        let available = self
            .available(budget)
            .map_err(|_| AggregateError::TooLarge)?;
        aggregate::count_values(values, available)?
            .try_into()
            .map_err(|_| AggregateError::TooLarge)
    }

    /// Use the same bins as Quick Plot. Only non-binary64 data needs a conversion buffer.
    pub fn histogram(&self, bins: usize, budget: usize) -> Result<Self, AggregateError> {
        let mut available = self
            .available(budget)
            .map_err(|_| AggregateError::TooLarge)?;
        let mut converted;
        let values = match self.samples() {
            Samples::Float64(v) | Samples::DateTime(v) => v,
            Samples::Text(_) | Samples::Complex128(_) => return Err(AggregateError::TypeMismatch),
            samples => {
                converted =
                    reserve(samples.len(), available).map_err(|_| AggregateError::TooLarge)?;
                self.for_each_number(|x| converted.push(x))
                    .map_err(|_| AggregateError::TypeMismatch)?;
                available = available
                    .checked_sub(converted.capacity() * size_of::<f64>())
                    .ok_or(AggregateError::TooLarge)?;
                &converted
            }
        };
        aggregate::histogram_values(values, self.unit(), bins, available)?
            .try_into()
            .map_err(|_| AggregateError::TooLarge)
    }
}
