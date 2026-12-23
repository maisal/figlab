//! One-dimensional numeric arrays and their coordinates (spec.md 5.1).

use crate::data::Samples;
use std::sync::{Arc, OnceLock};

/// Evenly spaced coordinates along one dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct Coordinates {
    /// The coordinate of point zero.
    pub start: f64,
    /// The difference between successive coordinates.
    pub step: f64,
    /// The coordinate unit, or an empty string for no unit.
    pub unit: String,
}

impl Coordinates {
    /// Keep the exact start at point zero, even with a nonfinite step.
    pub(crate) fn at(&self, index: usize) -> f64 {
        if index == 0 {
            self.start
        } else {
            crate::shaped::canonical(self.start + index as f64 * self.step)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Ascending,
    AscendingWithGaps,
    Unsorted,
}

/// A column of samples in their original order. A NaN marks a missing sample.
#[derive(Debug)]
pub struct NumericArray {
    pub(crate) samples: Arc<Samples>,
    // The samples are immutable. All lines using this x array share one check.
    pub(crate) order: OnceLock<Order>,
    /// The unit of the samples, or an empty string for no unit.
    pub data_unit: Arc<String>,
    // A vector shares the axis storage with its typed array. Only x is present.
    pub(crate) axes: Arc<[Option<Coordinates>; 2]>,
    /// One label per point when this dimension names categories.
    pub dimension_labels: Option<Arc<Vec<String>>>,
    /// Free text. An imported column starts with its file and import settings.
    pub note: Arc<String>,
    /// Original metadata lines shared by the notes of all columns of a file.
    pub note_preamble: Arc<[String]>,
}

impl NumericArray {
    /// Take ownership of the samples with no units or coordinates set.
    pub fn new(values: Vec<f64>) -> Self {
        Self {
            samples: Arc::new(Samples::Float64(values)),
            order: OnceLock::new(),
            data_unit: Arc::default(),
            axes: Arc::new([None, None]),
            dimension_labels: None,
            note: Arc::default(),
            note_preamble: Arc::default(),
        }
    }

    /// Read the complete note without duplicating a file's preamble in memory.
    pub fn note_lines(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.note.as_str()).chain(self.note_preamble.iter().map(String::as_str))
    }

    /// Borrow the samples, including any NaNs.
    pub fn values(&self) -> &[f64] {
        match &*self.samples {
            Samples::Float64(v) | Samples::DateTime(v) => v,
            _ => unreachable!("only binary64 vectors have a plot view"),
        }
    }

    pub(crate) fn order(&self) -> Order {
        *self.order.get_or_init(|| {
            let mut previous = f64::NEG_INFINITY;
            let mut order = Order::Ascending;
            for &x in self.values() {
                if x.is_nan() {
                    order = Order::AscendingWithGaps;
                } else if x < previous {
                    return Order::Unsorted;
                } else {
                    previous = x;
                }
            }
            order
        })
    }

    /// Whether the nonmissing samples are in ascending order, allowing ties.
    pub fn is_ascending(&self) -> bool {
        self.order() != Order::Unsorted
    }

    /// The number of samples, including missing ones.
    pub fn len(&self) -> usize {
        self.values().len()
    }

    /// Whether the array contains no samples.
    pub fn is_empty(&self) -> bool {
        self.values().is_empty()
    }

    /// `None` means unset. An explicit start of 0 and step of 1 use `Some`.
    pub fn coordinates(&self) -> Option<&Coordinates> {
        self.axes[0].as_ref()
    }

    /// Replace the coordinates without copying the previous unit.
    pub fn set_coordinates(&mut self, axis: Option<Coordinates>) {
        self.axes = Arc::new([axis, None]);
    }

    /// Return the coordinate at a zero-based index.
    /// Return `None` if coordinates are unset or the index is out of range.
    pub fn coordinate_at(&self, index: usize) -> Option<f64> {
        let axis = self.coordinates()?;
        if index >= self.len() {
            return None;
        }
        Some(axis.at(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_keeps_the_original_shared_metadata_lines() {
        let mut array = NumericArray::new(vec![1.0]);
        array.note = Arc::new("file=scan.csv".into());
        array.note_preamble = Arc::from(["instrument".to_string(), String::new()]);
        assert_eq!(
            array.note_lines().collect::<Vec<_>>(),
            ["file=scan.csv", "instrument", ""]
        );
    }

    #[test]
    fn empty_array_has_no_points_even_with_coordinates() {
        let mut array = NumericArray::new(vec![]);
        array.set_coordinates(Some(Coordinates {
            start: 5.0,
            step: 0.5,
            unit: "s".into(),
        }));
        assert!(array.is_empty());
        assert_eq!(array.len(), 0);
        assert_eq!(array.coordinate_at(0), None);
    }

    #[test]
    fn explicit_index_coordinates_are_distinct_from_unset() {
        let mut array = NumericArray::new(vec![-2.0]);
        assert!(!array.is_empty());
        assert_eq!(array.len(), 1);
        assert_eq!(array.values(), &[-2.0]);
        assert!(array.data_unit.is_empty());
        assert_eq!(array.coordinates(), None);
        assert_eq!(array.coordinate_at(0), None);

        array.set_coordinates(Some(Coordinates {
            start: 0.0,
            step: 1.0,
            unit: String::new(),
        }));
        assert_eq!(array.coordinate_at(0), Some(0.0));
        assert_eq!(array.coordinate_at(1), None);
    }

    #[test]
    fn first_coordinate_keeps_the_sign_of_zero() {
        let mut array = NumericArray::new(vec![3.0, 2.0]);
        array.set_coordinates(Some(Coordinates {
            start: -0.0,
            step: 0.5,
            unit: String::new(),
        }));
        assert_eq!(
            array.coordinate_at(0).unwrap().to_bits(),
            (-0.0_f64).to_bits()
        );
        assert_eq!(array.coordinate_at(1), Some(0.5));
    }

    #[test]
    fn missing_samples_keep_their_coordinates() {
        let mut array = NumericArray::new(vec![4.0, f64::NAN, -1.5, 6.0]);
        array.data_unit = Arc::new("counts".into());
        array.set_coordinates(Some(Coordinates {
            start: -1.0,
            step: 0.25,
            unit: "meV".into(),
        }));

        assert_eq!(*array.data_unit, "counts");
        assert_eq!(array.coordinates().unwrap().unit, "meV");
        assert_eq!(array.len(), 4);
        assert_eq!(array.values()[0], 4.0);
        assert!(array.values()[1].is_nan());
        assert_eq!(&array.values()[2..], &[-1.5, 6.0]);
        assert_eq!(array.coordinate_at(0), Some(-1.0));
        assert_eq!(array.coordinate_at(1), Some(-0.75));
        assert_eq!(array.coordinate_at(3), Some(-0.25));
        assert_eq!(array.coordinate_at(4), None);
    }
}
