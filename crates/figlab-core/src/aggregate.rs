//! Counts for numeric histograms and category axes (spec.md 8.3.1).

pub mod bars;

use crate::array::{Coordinates, NumericArray};
use std::collections::HashMap;

// Use the same memory estimate on native and wasm (spec.md 13).
const BUDGET: usize = 2_000_000_000;

/// Why a set of counts could not be produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggregateError {
    /// A histogram needs at least one bin.
    ZeroBins,
    /// The histogram has no finite samples to set its range.
    NoFiniteSamples,
    /// The bin width, centers or boundaries cannot be represented.
    InvalidRange,
    /// The requested operation needs a different sample type.
    TypeMismatch,
    /// The memory estimate exceeds the budget or an allocation failed.
    TooLarge,
}

use AggregateError::{InvalidRange, NoFiniteSamples, TooLarge, ZeroBins};

fn copy_text(text: &str) -> Result<String, AggregateError> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len()).map_err(|_| TooLarge)?;
    copy.push_str(text);
    Ok(copy)
}

/// Count finite samples in equal-width bins. The first coordinate is the
/// center of the first bin. The step is the bin width in the input data unit.
pub fn histogram(input: &NumericArray, bins: usize) -> Result<NumericArray, AggregateError> {
    histogram_values(input.values(), &input.data_unit, bins, BUDGET)
}

pub(crate) fn histogram_values(
    values: &[f64],
    unit: &str,
    bins: usize,
    budget: usize,
) -> Result<NumericArray, AggregateError> {
    if bins == 0 {
        return Err(ZeroBins);
    }
    // Allow one count and one internal boundary per bin.
    let space = bins.saturating_mul(16).saturating_add(unit.len());
    if space > budget
        || values
            .len()
            .saturating_mul(8)
            .saturating_add(unit.len())
            .saturating_add(space)
            > BUDGET
    {
        return Err(TooLarge);
    }
    let finite = values.iter().copied().filter(|v| v.is_finite());
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let mut samples = 0usize;
    for value in finite.clone() {
        // Keep the first sign for a tie between -0.0 and 0.0 on every target.
        if value < low {
            low = value;
        }
        if value > high {
            high = value;
        }
        samples += 1;
    }
    if samples == 0 {
        return Err(NoFiniteSamples);
    }

    let n = bins as f64;
    let span = high - low;
    let (start, step) = if low == high {
        // Center a unit interval on the constant, including for a single bin.
        (low - (n - 1.0) / (2.0 * n), 1.0 / n)
    } else {
        // Opposite signs can overflow the span even for a finite bin width.
        let width = if span.is_finite() {
            span / n
        } else {
            high / n - low / n
        };
        (low + width / 2.0, width)
    };
    if !step.is_finite() || step <= 0.0 || !start.is_finite() {
        return Err(InvalidRange);
    }

    let mut edges = Vec::new();
    if low != high {
        edges.try_reserve_exact(bins - 1).map_err(|_| TooLarge)?;
    }
    let mut previous = start;
    for i in 1..bins {
        let center = start + i as f64 * step;
        if !center.is_finite() || center <= previous {
            return Err(InvalidRange);
        }
        if low != high {
            // Interpolate from the endpoints. Adding a rounded width
            // repeatedly can move an exact boundary into the previous bin.
            let weighted = low * (bins - i) as f64 + high * i as f64;
            let edge = if weighted.is_finite() {
                weighted / n
            } else {
                low + i as f64 * step
            };
            if !(previous < edge && edge < center) {
                return Err(InvalidRange);
            }
            edges.push(edge);
        }
        previous = center;
    }
    let mut counts = Vec::new();
    counts.try_reserve_exact(bins).map_err(|_| TooLarge)?;
    counts.resize(bins, 0.0);
    if low == high {
        counts[bins / 2] = samples as f64;
    } else {
        for value in finite {
            // An internal boundary belongs to the bin on its right.
            counts[edges.partition_point(|edge| *edge <= value)] += 1.0;
        }
    }
    let mut result = NumericArray::new(counts);
    result.set_coordinates(Some(Coordinates {
        start,
        step,
        unit: copy_text(unit)?,
    }));
    Ok(result)
}

/// Count exact strings in order of first appearance. Only `None` is missing.
/// The result has one dimension label per count and no numeric coordinates.
pub fn count(input: &[Option<String>]) -> Result<NumericArray, AggregateError> {
    count_values(input, BUDGET)
}

pub(crate) fn count_values(
    input: &[Option<String>],
    budget: usize,
) -> Result<NumericArray, AggregateError> {
    let mut remaining = BUDGET
        .checked_sub(input.len().saturating_mul(24))
        .ok_or(TooLarge)?;
    for value in input.iter().flatten() {
        remaining = remaining.checked_sub(value.len()).ok_or(TooLarge)?;
    }
    remaining = remaining.min(budget);
    let mut positions = HashMap::<&str, usize>::new();
    let mut labels = Vec::new();
    let mut counts = Vec::new();
    for value in input.iter().flatten() {
        if let Some(&index) = positions.get(value.as_str()) {
            counts[index] += 1.0;
            continue;
        }
        // Reserve space for a label, count, borrowed key and growth of
        // all three buffers. Copy each distinct string only once.
        remaining = remaining.checked_sub(256 + value.len()).ok_or(TooLarge)?;
        positions.try_reserve(1).map_err(|_| TooLarge)?;
        counts.try_reserve(1).map_err(|_| TooLarge)?;
        labels.try_reserve(1).map_err(|_| TooLarge)?;
        positions.insert(value, counts.len());
        labels.push(copy_text(value)?);
        counts.push(1.0);
    }
    let mut result = NumericArray::new(counts);
    result.dimension_labels = Some(labels.into());
    Ok(result)
}
