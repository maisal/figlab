//! Bar positions shared by drawing and hit testing. Input points are sorted
//! by category index or by bin center. Keep missing Y slots in every series.

use crate::{line::LogAxes, math::log10};

/// How the selected points share the space along X.
#[derive(Clone, Copy, Debug)]
pub enum Arrangement {
    /// Draw one bar per series in each group.
    Group,
    /// Stack the positive and negative components separately.
    Stack,
    /// Draw one series with touching bars.
    Histogram {
        /// Common bin width in the original coordinates.
        width: f64,
    },
}

/// Bounds in plot units, before clipping. On log axes the baseline can be
/// negative infinity. It clips to the edge of the plot.
pub struct Bar {
    /// Index in the visible series list.
    pub series: usize,
    /// Row in the ordered category or bin data.
    pub index: usize,
    /// Left and right edges.
    pub x: [f64; 2],
    /// Base and end of the bar.
    pub y: [f64; 2],
}

impl Arrangement {
    /// Emit each visible bar. Return None for mismatched rows, an invalid
    /// bin or a stack outside the representable range.
    pub fn visit(
        self,
        lines: &[&[[f64; 2]]],
        logs: LogAxes,
        mut emit: impl FnMut(Bar),
    ) -> Option<()> {
        let Some(&first) = lines.first() else {
            return Some(());
        };
        if lines.iter().any(|line| line.len() != first.len()) {
            return None;
        }
        let mut begin = 0;
        while begin < first.len() {
            let x = first[begin][0];
            if !x.is_finite() || begin > 0 && x < first[begin - 1][0] {
                return None;
            }
            let mut end = begin + 1;
            while end < first.len() && first[end][0] == x {
                end += 1;
            }
            let slot = 0.7 / (end - begin) as f64;
            for (index, _) in first.iter().enumerate().take(end).skip(begin) {
                let left = x - 0.35 + (index - begin) as f64 * slot;
                let mut sums = [0., 0.];
                for (series, line) in lines.iter().enumerate() {
                    let [coordinate, value] = line[index];
                    if coordinate != x {
                        return None;
                    }
                    if !value.is_finite() || logs.y && value <= 0. {
                        continue;
                    }
                    let (mut edges, mut y) = match self {
                        Self::Histogram { width } => {
                            if lines.len() != 1
                                || end != begin + 1
                                || !width.is_finite()
                                || width <= 0.
                            {
                                return None;
                            }
                            // Derive shared edges from the same two centers.
                            let lo = if index == 0 {
                                (x - width / 2.).max(f64::MIN)
                            } else {
                                x.midpoint(line[index - 1][0])
                            };
                            let hi = line.get(index + 1).map_or_else(
                                || (x + width / 2.).min(f64::MAX),
                                |next| x.midpoint(next[0]),
                            );
                            if lo >= hi {
                                return None;
                            }
                            ([lo, hi], [0., value])
                        }
                        Self::Group => {
                            let width = slot / lines.len() as f64;
                            let start = left + series as f64 * width;
                            ([start, start + width], [0., value])
                        }
                        Self::Stack => {
                            let total = &mut sums[usize::from(value < 0.)];
                            let base = *total;
                            *total += value;
                            if !total.is_finite() {
                                return None;
                            }
                            ([left, left + slot], [base, *total])
                        }
                    };
                    if logs.x {
                        if x <= 0. {
                            continue;
                        }
                        edges = [log10(edges[0].max(0.)), log10(edges[1])];
                    }
                    if logs.y {
                        y = y.map(log10);
                    }
                    emit(Bar {
                        series,
                        index,
                        x: edges,
                        y,
                    });
                }
            }
            begin = end;
        }
        Some(())
    }
}
