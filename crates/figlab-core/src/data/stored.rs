//! Indexed copies without arithmetic. Keep the original type until a
//! scalar is used as a number or an expression needs interpolation.

use super::*;
use ArrayError::TooLarge;

/// A point or a slice, as stored. String selections use [TextValue].
pub enum Stored {
    /// A single point can fill any selection.
    Point(StoredPoint),
    /// A range keeps its dimensions, even at length one.
    Array(Array),
}

impl ElementType {
    /// Whether a direct assignment can use the stored samples. Wide integers
    /// must change signedness without a round trip through binary64.
    pub fn accepts_stored(self, source: Self) -> bool {
        self != Self::Text
            && (self == source
                || matches!(
                    (self, source),
                    (Self::Int64, Self::Uint64) | (Self::Uint64, Self::Int64)
                ))
    }
}

impl Stored {
    // The two 64-bit integer types share exactly the range 0..=i64::MAX.
    // Use binary64 only for the error payload, never for the range check.
    fn check_sign_change(&self) -> Result<(), WriteError> {
        let invalid = match self {
            Self::Point(StoredPoint(Sample::Int64(n))) if *n < 0 => Some(*n as f64),
            Self::Point(StoredPoint(Sample::Uint64(n))) if *n > i64::MAX as u64 => Some(*n as f64),
            Self::Point(_) => None,
            Self::Array(a) => match a.samples() {
                Samples::Int64(v) => v.iter().find(|&&n| n < 0).map(|&n| n as f64),
                Samples::Uint64(v) => v.iter().find(|&&n| n > i64::MAX as u64).map(|&n| n as f64),
                _ => return Err(WriteError::TypeMismatch),
            },
        };
        match invalid {
            Some(n) => Err(WriteError::IntegerConversion(n)),
            None => Ok(()),
        }
    }
}

impl StoredPoint {
    /// Read the point as a language number. Only this step can round a
    /// wide integer. Complex arithmetic has no scalar form in the MVP.
    pub fn number(&self) -> Result<f64, WriteError> {
        Ok(match self.0 {
            Sample::Float64(v) | Sample::DateTime(v) => v,
            Sample::Float32(v) if v.is_nan() => f64::NAN,
            Sample::Float32(v) => v.into(),
            Sample::Int8(v) => v.into(),
            Sample::Int16(v) => v.into(),
            Sample::Int32(v) => v.into(),
            Sample::Int64(v) => v as f64,
            Sample::Uint8(v) => v.into(),
            Sample::Uint16(v) => v.into(),
            Sample::Uint32(v) => v.into(),
            Sample::Uint64(v) => v as f64,
            Sample::Text(_) | Sample::Complex128(_) => return Err(WriteError::TypeMismatch),
        })
    }
}

impl Array {
    /// Copy stored samples in the selected order. Return None only if a
    /// coordinate is between points and needs binary64 interpolation.
    pub fn read_stored(
        &self,
        selectors: &[Selector],
        budget: usize,
    ) -> Result<Option<Stored>, WriteError> {
        if matches!(self.samples(), Samples::Text(_)) {
            return Err(WriteError::TypeMismatch);
        }
        let slice = shaped::Slice::resolve(self.shape, self.coordinates(), selectors)?;
        if slice.interpolates() {
            return Ok(None);
        }
        let Some(shape) = slice.shape() else {
            let index = slice.offsets().next().expect("point has a checked offset");
            return Ok(Some(Stored::Point(self.samples.point(index))));
        };

        let mut budget = budget.min(LIMIT.checked_sub(self.bytes()).ok_or(TooLarge)?);
        let mut axes = [None, None];
        for (out, axis) in axes.iter_mut().zip(slice.axes(self.coordinates())) {
            if let Some((axis, start)) = axis {
                budget = budget.checked_sub(axis.unit.len()).ok_or(TooLarge)?;
                *out = Some(Coordinates {
                    start,
                    ..copy_axis(axis)?
                });
            }
        }
        let samples = self.samples.gather(slice, shape.point_count()?, budget)?;
        let mut result = Self::new(shape, samples)?;
        result.coordinates = Arc::new(axes);
        result.unit = Arc::clone(&self.unit);
        Ok(Some(Stored::Array(result)))
    }

    pub(crate) fn assign_stored(
        &mut self,
        selectors: Option<&[Selector]>,
        rhs: &Stored,
        budget: usize,
    ) -> Result<(), WriteError> {
        let (element, source) = match rhs {
            Stored::Point(p) => (p.element_type(), None),
            Stored::Array(a) => (a.samples.element_type(), Some((a.shape, a.coordinates()))),
        };
        let target = self.samples.element_type();
        if !target.accepts_stored(element) {
            return Err(WriteError::TypeMismatch);
        }
        let full = [Selector::Points(None, None); 2];
        let all = &full[..self.shape.dimensions()];
        let axes = self.coordinates();
        let slice = shaped::destination(self.shape, axes, selectors.unwrap_or(all), source)?;
        if target != element {
            rhs.check_sign_change()?;
        }
        if slice.offsets().next().is_none() {
            return Ok(());
        }

        // Stage a copy only when a plot or another array still has a
        // reference. Complete the last fallible step before the first write.
        if Arc::get_mut(&mut self.samples).is_none() {
            let mut available = LIMIT.checked_sub(self.bytes()).ok_or(TooLarge)?;
            if let Stored::Array(a) = rhs
                && !Arc::ptr_eq(&a.samples, &self.samples)
            {
                available = available.checked_sub(a.bytes()).ok_or(TooLarge)?;
            }
            let whole = shaped::Slice::resolve(self.shape, self.coordinates(), all)?;
            let fresh = self
                .samples
                .gather(whole, self.samples.len(), budget.min(available))?;
            self.samples = Arc::new(fresh);
        }
        Arc::get_mut(&mut self.samples)
            .expect("only the destination owns this buffer")
            .put(rhs, slice);
        self.column.take();
        Ok(())
    }
}
