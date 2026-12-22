//! Select line points on the side that owns the arrays (spec.md 6.7.1 and 9.3).

use figlab_core::line::{LineError, LineTrace, Resolution};
use figlab_core::store::Store;
use std::fmt;

/// An array lookup or a check on the current data failed.
#[derive(Debug, PartialEq, Eq)]
pub enum SelectionError {
    /// The array path in the graph no longer resolves.
    MissingArray(String),
    /// The line cannot be drawn at the requested resolution.
    Line(LineError),
}

impl fmt::Display for SelectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let error = match self {
            Self::MissingArray(path) => return write!(f, "cannot resolve array '{path}'"),
            Self::Line(error) => error,
        };
        f.write_str(match error {
            LineError::LengthMismatch => "the x and y arrays have different lengths",
            LineError::UnsortedX => "the x array is not in ascending order",
            LineError::InvalidRange => "invalid x range",
            LineError::InvalidResolution => "invalid plot resolution",
        })
    }
}

impl std::error::Error for SelectionError {}

/// Use the plot width without margins. Screen size has no effect on SVG.
pub fn export_resolution(width_pt: f64) -> Resolution {
    Resolution::Export {
        width_pt,
        dpi: 1200,
    }
}

/// Prepare one line per (x, y) pair in trace order, using a shared automatic
/// x range. The caller can pass paths without transferring a graph or arrays.
pub fn select_lines(
    store: &Store,
    paths: &[(&str, &str)],
    resolution: Resolution,
) -> Result<Vec<Vec<[f64; 2]>>, SelectionError> {
    let array = |path: &str| {
        store
            .array(path)
            .map(|a| a.array)
            .map_err(|_| SelectionError::MissingArray(path.to_owned()))
    };
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut lines = Vec::with_capacity(paths.len());
    for &(x, y) in paths {
        let (x, y) = (array(x)?, array(y)?);
        // Only pairs that layout can draw contribute to the bounds.
        let mut visible = x
            .values()
            .iter()
            .zip(y.values())
            .filter_map(|(&x, &y)| (x.is_finite() && y.is_finite()).then_some(x));
        if let Some(first) = visible.next() {
            min = min.min(first);
            max = max.max(visible.next_back().unwrap_or(first));
        }
        // This checks ascending order before using the bounds above.
        lines.push(LineTrace::new(x, y).map_err(SelectionError::Line)?);
    }
    if min >= max {
        // All visible points fall in one column, or there are none.
        let center = if min == max { min } else { 0.0 };
        let pad = (0.05 * center.abs()).max(1.0);
        min = (center - pad).max(f64::MIN);
        max = (center + pad).min(f64::MAX);
    }
    lines
        .into_iter()
        .map(|mut line| {
            line.select(min, max, resolution)
                .map_err(SelectionError::Line)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_core::{array::NumericArray, store::OnConflict};

    fn columns(input: &[(&str, &[f64])]) -> Store {
        let mut store = Store::default();
        for (name, data) in input {
            store
                .insert_array(name, NumericArray::new(data.to_vec()), OnConflict::Reject)
                .unwrap();
        }
        store
    }

    #[test]
    fn share_the_x_range_across_traces_but_use_the_requested_resolution() {
        let store = columns(&[
            ("time", &[0., 1., 2., 3.]),
            ("later", &[8., 9., 10., 11.]),
            ("signal", &[1., 2., 3., 4.]),
        ]);
        let paths = [("root.later", "root.signal"), ("root.time", "root.signal")];
        let screen = select_lines(&store, &paths, Resolution::Screen { columns: 2 }).unwrap();
        assert_eq!(screen[0], [[8., 1.], [11., 4.]]);
        assert_eq!(screen[1], [[0., 1.], [3., 4.]]);
        let export = select_lines(&store, &paths, export_resolution(1.)).unwrap();
        assert!(export.iter().all(|line| line.len() == 4));
    }

    #[test]
    fn one_visible_x_or_no_visible_pairs() {
        let store = columns(&[
            ("time", &[2., 2.]),
            ("signal", &[1., 2.]),
            ("missing", &[f64::NAN; 2]),
        ]);
        let resolution = export_resolution(72.);
        let one = select_lines(&store, &[("time", "signal")], resolution).unwrap();
        assert_eq!(one[0], [[2., 1.], [2., 2.]]);
        let none = select_lines(&store, &[("time", "missing")], resolution).unwrap();
        assert!(none[0].is_empty());
    }

    #[test]
    fn invalid_pairs_fail_before_rendering() {
        let store = columns(&[("time", &[2., 1.]), ("signal", &[1., 2.]), ("short", &[1.])]);
        for (pair, error) in [
            (
                ("time", "signal"),
                SelectionError::Line(LineError::UnsortedX),
            ),
            (
                ("signal", "short"),
                SelectionError::Line(LineError::LengthMismatch),
            ),
            (
                ("signal", "absent"),
                SelectionError::MissingArray("absent".into()),
            ),
        ] {
            assert_eq!(
                select_lines(&store, &[pair], export_resolution(72.)).unwrap_err(),
                error
            );
        }
    }
}
