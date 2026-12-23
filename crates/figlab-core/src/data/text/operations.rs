//! String operators on vectors and matrices (language.md 4.2 and 4.3).

use super::*;
use crate::shaped::{Binary, Layout, layout};
use std::cmp::Ordering::{self, Equal, Greater, Less};

fn comparison(op: Binary) -> Result<fn(Option<Ordering>) -> bool, WriteError> {
    // Missing samples are unordered. As for NaN, only != is true.
    Ok(match op {
        Binary::Equal => |order| order == Some(Equal),
        Binary::NotEqual => |order| order != Some(Equal),
        Binary::Less => |order| order == Some(Less),
        Binary::LessEqual => |order| matches!(order, Some(Less | Equal)),
        Binary::Greater => |order| order == Some(Greater),
        Binary::GreaterEqual => |order| matches!(order, Some(Greater | Equal)),
        _ => return Err(WriteError::TypeMismatch),
    })
}

fn result(layout: Layout, samples: Samples) -> Result<Array, WriteError> {
    let mut out = Array::new(layout.shape, samples)?;
    out.coordinates = Arc::new(layout.axes);
    Ok(out)
}

// Check all selected bytes before copying a broadcast string many times.
fn check_text(
    n: usize,
    lengths: impl Iterator<Item = usize>,
    budget: usize,
) -> Result<(), WriteError> {
    let mut available = budget
        .checked_sub(n.saturating_mul(TEXT_SLOT))
        .ok_or(TooLarge)?;
    for len in lengths {
        available = available.checked_sub(len).ok_or(TooLarge)?;
    }
    Ok(())
}

fn concatenate<'a>(
    n: usize,
    pairs: impl Iterator<Item = Option<(&'a str, &'a str)>> + Clone,
    budget: usize,
) -> Result<Samples, WriteError> {
    check_text(
        n,
        pairs
            .clone()
            .flatten()
            .map(|(a, b)| a.len().saturating_add(b.len())),
        budget,
    )?;
    let mut out = reserve(n, budget)?;
    for pair in pairs {
        let text = if let Some((a, b)) = pair {
            let mut joined = String::new();
            joined
                .try_reserve_exact(a.len() + b.len())
                .map_err(|_| TooLarge)?;
            joined.push_str(a);
            joined.push_str(b);
            Some(joined)
        } else {
            None
        };
        out.push(text);
    }
    Ok(Samples::Text(out))
}

impl TextValue {
    fn metadata(&self) -> shaped::Operand<'_> {
        match self {
            Self::Scalar(_) => None,
            Self::Array(a) => Some((a.shape(), a.coordinates())),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Scalar(s) => s.capacity(),
            Self::Array(a) => a.bytes(),
        }
    }

    fn remaining(&self, other: &Self) -> Result<usize, ArrayError> {
        let available = LIMIT.checked_sub(self.bytes()).ok_or(TooLarge)?;
        let extra = match (self, other) {
            (Self::Array(left), Self::Array(right)) => right.additional_bytes(Some(left)),
            _ if std::ptr::eq(self, other) => 0,
            _ => other.bytes(),
        };
        available.checked_sub(extra).ok_or(TooLarge)
    }

    fn points(&self, n: usize) -> Result<impl Iterator<Item = Option<&str>> + Clone, WriteError> {
        let (one, values) = match self {
            Self::Scalar(s) => (Some(s.as_str()), &[][..]),
            Self::Array(a) => (None, a.strings()?),
        };
        Ok((0..n).map(move |i| one.or_else(|| values[i].as_deref())))
    }

    /// Concatenate or compare two strings when at least one operand is an array.
    pub fn binary_array(
        &self,
        op: Binary,
        right: &Self,
        budget: usize,
    ) -> Result<Array, WriteError> {
        let mut available = self.remaining(right)?.min(budget);
        let layout = layout([self.metadata(), right.metadata()], &mut available)?
            .ok_or(WriteError::TypeMismatch)?;
        let n = layout.shape.point_count()?;
        let pairs = self.points(n)?.zip(right.points(n)?).map(|(a, b)| a.zip(b));
        let data = if op == Binary::Add {
            concatenate(n, pairs, available)?
        } else {
            let compare = comparison(op)?;
            let mut out = reserve(n, available)?;
            out.extend(pairs.map(|pair| f64::from(compare(pair.map(|(a, b)| a.cmp(b))))));
            Samples::Float64(out)
        };
        result(layout, data)
    }

    /// Select strings with a numeric mask. At least one operand must be an array.
    pub fn select_array(
        condition: &Value,
        yes: &Self,
        no: &Self,
        budget: usize,
    ) -> Result<Array, WriteError> {
        let mut available = yes.remaining(no)?;
        let mask = match condition {
            Value::Scalar(_) => None,
            Value::Array(a) => {
                available = available.checked_sub(a.bytes()).ok_or(TooLarge)?;
                Some((a.shape(), a.coordinates()))
            }
        };
        available = available.min(budget);
        let layout = layout([mask, yes.metadata(), no.metadata()], &mut available)?
            .ok_or(WriteError::TypeMismatch)?;
        let n = layout.shape.point_count()?;
        let selected = yes
            .points(n)?
            .zip(no.points(n)?)
            .enumerate()
            .map(|(i, (a, b))| if condition.at(i) != 0.0 { a } else { b });
        check_text(n, selected.clone().flatten().map(str::len), available)?;
        result(layout, samples(n, selected, available)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn array() -> Array {
        let shape = Shape::Matrix {
            columns: 1,
            rows: 1,
        };
        let mut a = Array::new(shape, Samples::Text(vec![Some("red".into())])).unwrap();
        a.set_coordinates(
            0,
            Some(Coordinates {
                start: 0.,
                step: 1.,
                unit: "s".into(),
            }),
        )
        .unwrap();
        a.set_labels(0, Some(vec!["x".into()])).unwrap();
        a.set_labels(1, Some(vec!["y".into()])).unwrap();
        a
    }

    fn check(a: &Array, b: &Array, bytes: usize) {
        let left = TextValue::Array(a.clone());
        let right = TextValue::Array(b.clone());
        assert_eq!(left.remaining(&right), Ok(LIMIT - bytes));
        assert_eq!(right.remaining(&left), Ok(LIMIT - bytes));
    }

    #[test]
    fn cloned_and_independent_inputs_are_charged_by_buffer_identity() {
        let a = array();
        check(&a, &a, a.bytes());
        let other = array();
        check(&a, &other, a.bytes() + other.bytes());
    }

    #[test]
    fn changing_axes_or_labels_only_charges_the_replaced_buffers() {
        let a = array();
        let mut b = a.clone();
        let mut unit = String::with_capacity(17);
        unit.push_str("ms");
        let axes = unit.capacity();
        b.set_coordinates(
            0,
            Some(Coordinates {
                start: 1.,
                step: 2.,
                unit,
            }),
        )
        .unwrap();
        check(&a, &b, a.bytes() + axes);

        let mut c = a.clone();
        let mut names = Vec::with_capacity(4);
        names.push("renamed".to_owned());
        let labels = names.capacity() * TEXT_SLOT + names[0].capacity();
        c.set_labels(1, Some(names)).unwrap();
        check(&a, &c, a.bytes() + labels);
        check(&b, &c, a.bytes() + axes + labels);
    }
}
