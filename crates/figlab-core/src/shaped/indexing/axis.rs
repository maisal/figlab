//! Resolve one dimension without allocating a list of points.

use super::{Coordinates, IndexError, Selector, canonical};

#[derive(Clone, Copy)]
pub(super) enum Weight {
    FromFirst { distance: f64, span: f64 },
    FromSecond { distance: f64, span: f64 },
}

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub first: usize,
    pub len: usize,
    pub keep: bool,
    // Only a coordinate point between two samples has a weight.
    pub weight: Option<Weight>,
}

impl Selection {
    pub fn point(first: usize) -> Self {
        Self {
            first,
            len: 1,
            keep: false,
            weight: None,
        }
    }

    fn range(first: usize, end: usize) -> Self {
        Self {
            first,
            len: end.saturating_sub(first),
            keep: true,
            weight: None,
        }
    }

    pub fn resolve(
        dimension: usize,
        len: usize,
        axis: Option<&Coordinates>,
        selector: Selector,
    ) -> Result<Self, IndexError> {
        let invalid = |index| IndexError::OutOfRange {
            dimension,
            index,
            len,
        };
        let point = |index: f64| {
            if index >= 0.0 && index < len as f64 && index == index.trunc() {
                Ok(index as usize)
            } else {
                Err(invalid(index))
            }
        };
        let given = match selector {
            Selector::Point(i) => return Ok(Self::point(point(i)?)),
            Selector::Points(first, last) => {
                let first = first.map(point).transpose()?.unwrap_or(0);
                let end = last.map(point).transpose()?.map_or(len, |i| i + 1);
                return Ok(Self::range(first, end));
            }
            Selector::Coordinate(d, _) | Selector::Coordinates(d, ..) => d,
        };
        if given != dimension {
            return Err(IndexError::WrongDimension {
                expected: dimension,
                given,
            });
        }
        let axis = axis.ok_or(IndexError::MissingCoordinates(dimension))?;
        if len == 0 {
            return Err(match selector {
                Selector::Coordinate(_, x)
                | Selector::Coordinates(_, Some(x), _)
                | Selector::Coordinates(_, None, Some(x)) => invalid(x),
                _ => IndexError::EmptyCoordinates(dimension),
            });
        }
        let last = coordinate(axis, len - 1);
        if !axis.start.is_finite() || !last.is_finite() {
            return Err(IndexError::InvalidCoordinates(dimension));
        }

        // Search the actual binary64 coordinates. Inverting the formula and
        // rounding can skip an endpoint, especially for a fractional step.
        let descending = last < axis.start;
        let ordered = |x: f64| if descending { -x } else { x };
        let check = |x| {
            if ordered(axis.start) <= ordered(x) && ordered(x) <= ordered(last) {
                Ok(x)
            } else {
                Err(invalid(x))
            }
        };
        let at = |i| ordered(coordinate(axis, i));
        match selector {
            Selector::Coordinate(_, x) => {
                let target = ordered(check(x)?);
                let upper = partition(len, |i| at(i) < target);
                if at(upper) == target {
                    return Ok(Self::point(upper));
                }
                let lower = upper - 1;
                // Measure from the nearer sample. Subtracting a rounded
                // weight from one can erase a small, significant distance.
                let span = at(upper) - at(lower);
                // Rounding the second coordinate may push their difference
                // above MAX. In that case halve all three coordinates first.
                let (left, right, span) = if span.is_finite() {
                    (target - at(lower), at(upper) - target, span)
                } else {
                    let (a, x, b) = (at(lower) * 0.5, target * 0.5, at(upper) * 0.5);
                    (x - a, b - x, b - a)
                };
                let weight = if left <= right {
                    Weight::FromFirst {
                        distance: left,
                        span,
                    }
                } else {
                    Weight::FromSecond {
                        distance: right,
                        span,
                    }
                };
                Ok(Self {
                    weight: Some(weight),
                    ..Self::point(lower)
                })
            }
            Selector::Coordinates(_, first, end) => {
                let mut start = ordered(check(first.unwrap_or(axis.start))?);
                let mut stop = ordered(check(end.unwrap_or(last))?);
                // Accept low..high on a descending axis, too.
                if descending && start > stop {
                    std::mem::swap(&mut start, &mut stop);
                }
                let first = partition(len, |i| at(i) < start);
                let end = partition(len, |i| at(i) <= stop);
                if first >= end {
                    return Err(IndexError::EmptyCoordinates(dimension));
                }
                Ok(Self::range(first, end))
            }
            _ => unreachable!("point indices were resolved above"),
        }
    }
}

// The first point for which the predicate is false, or len.
fn partition(len: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, len);
    while low < high {
        let mid = low + (high - low) / 2;
        if before(mid) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

pub(super) fn coordinate(axis: &Coordinates, index: usize) -> f64 {
    if index == 0 {
        axis.start
    } else {
        canonical(axis.start + index as f64 * axis.step)
    }
}
