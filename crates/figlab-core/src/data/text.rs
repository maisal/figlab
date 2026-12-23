//! String selections share the numeric index and coordinate checks. Missing
//! strings survive a slice, but have no scalar spelling in the language.

mod operations;

use super::*;
use ArrayError::TooLarge;

/// An evaluated string scalar or string array.
pub enum TextValue {
    /// A scalar, also usable to fill any slice.
    Scalar(String),
    /// An array with string samples.
    Array(Array),
}

fn copy(text: &str, budget: &mut usize) -> Result<String, WriteError> {
    *budget = budget.checked_sub(text.len()).ok_or(TooLarge)?;
    let mut out = String::new();
    out.try_reserve_exact(text.len()).map_err(|_| TooLarge)?;
    out.push_str(text);
    Ok(out)
}

fn samples<'a>(
    n: usize,
    values: impl Iterator<Item = Option<&'a str>>,
    mut budget: usize,
) -> Result<Samples, WriteError> {
    budget = budget
        .checked_sub(n.saturating_mul(TEXT_SLOT))
        .ok_or(TooLarge)?;
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| TooLarge)?;
    for value in values {
        out.push(value.map(|s| copy(s, &mut budget)).transpose()?);
    }
    Ok(Samples::Text(out))
}

impl Array {
    fn strings(&self) -> Result<&[Option<String>], WriteError> {
        match self.samples() {
            Samples::Text(v) => Ok(v),
            _ => Err(WriteError::TypeMismatch),
        }
    }

    /// Read a string or a string array. Interpolation needs numeric data.
    pub fn read_text(
        &self,
        selectors: &[Selector],
        budget: usize,
    ) -> Result<TextValue, WriteError> {
        let values = self.strings()?;
        let mut budget = budget.min(LIMIT.saturating_sub(self.bytes()));
        let slice = shaped::Slice::resolve(self.shape, self.coordinates(), selectors)?;
        if selectors
            .iter()
            .any(|s| matches!(s, Selector::Coordinate(..)))
        {
            return Err(WriteError::TypeMismatch);
        }
        let mut selected = slice.offsets().map(|i| values[i].as_deref());
        let Some(shape) = slice.shape() else {
            let value = selected.next().flatten().ok_or(WriteError::TypeMismatch)?;
            return Ok(TextValue::Scalar(copy(value, &mut budget)?));
        };
        let mut axes = [None, None];
        for (out, axis) in axes.iter_mut().zip(slice.axes(self.coordinates())) {
            if let Some((axis, start)) = axis {
                *out = Some(Coordinates {
                    start,
                    step: axis.step,
                    unit: copy(&axis.unit, &mut budget)?,
                });
            }
        }
        let data = samples(shape.point_count()?, selected, budget)?;
        let mut array = Self::new(shape, data)?;
        array.coordinates = Arc::new(axes);
        array.unit = Arc::clone(&self.unit);
        Ok(TextValue::Array(array))
    }

    /// Replace selected strings together after validating all shapes and
    /// coordinates. A missing selector list means the whole array.
    pub fn assign_text(
        &mut self,
        selectors: Option<&[Selector]>,
        rhs: &TextValue,
        budget: usize,
    ) -> Result<(), WriteError> {
        let values = self.strings()?;
        let source = match rhs {
            TextValue::Scalar(_) => None,
            TextValue::Array(a) => Some((a.shape(), a.coordinates())),
        };
        let full = [Selector::Points(None, None); 2];
        let selectors = selectors.unwrap_or(&full[..self.shape.dimensions()]);
        let slice = shaped::destination(self.shape, self.coordinates(), selectors, source)?;
        let mut writes = slice.offsets().enumerate().peekable();
        let strings = match rhs {
            TextValue::Scalar(_) => &[][..],
            TextValue::Array(a) => a.strings()?,
        };
        let next = values.iter().enumerate().map(|(index, old)| {
            if let Some((i, _)) = writes.next_if(|&(_, offset)| offset == index) {
                match rhs {
                    TextValue::Scalar(s) => Some(s.as_str()),
                    TextValue::Array(_) => strings[i].as_deref(),
                }
            } else {
                old.as_deref()
            }
        });
        let budget = budget.min(LIMIT.saturating_sub(self.bytes()));
        self.samples = Arc::new(samples(values.len(), next, budget)?);
        self.column.take();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_slices_keep_missing_samples_and_fail_before_writing() {
        let original = || Samples::Text(vec![None, Some(String::new()), Some("end".into())]);
        let mut array = Array::new(Shape::Vector(3), original()).unwrap();
        let all = [Selector::Points(None, None)];
        let TextValue::Array(slice) = array.read_text(&all, 75).unwrap() else {
            panic!()
        };
        assert_eq!(slice.samples(), &original());
        assert!(matches!(
            array.read_text(&[Selector::Point(0.)], 100),
            Err(WriteError::TypeMismatch)
        ));
        let rhs = TextValue::Scalar("ab".into());
        assert_eq!(
            array.assign_text(None, &rhs, 77),
            Err(WriteError::Array(TooLarge))
        );
        assert_eq!(array.samples(), &original());
        array.assign_text(None, &rhs, 78).unwrap();
        assert_eq!(array.samples(), &Samples::Text(vec![Some("ab".into()); 3]));
    }
}
