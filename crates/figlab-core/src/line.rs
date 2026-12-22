//! Select points of an xy line for the screen or export (spec.md 9.3).
//!
//! The same M4 rules apply to a scan and to a query of the min/max pyramid
//! (ADR 0011). All indices refer to the original samples.

use crate::array::{NumericArray, Order};
use std::ops::{Deref, Range};

mod hover;
pub use hover::{HoverPoint, HoverQuery};

/// Screen axes drawn on a base-10 log scale. Both are linear by default.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LogAxes {
    /// Measure horizontal positions in decades.
    pub x: bool,
    /// Break the line where y is not positive.
    pub y: bool,
}

impl LogAxes {
    /// The horizontal position of a drawable pair for automatic bounds.
    /// Pass elapsed seconds for date-time data.
    pub fn visible_x(self, x: f64, y: f64) -> Option<f64> {
        self.visible(x, y).then(|| self.position(x))
    }

    fn visible(self, x: f64, y: f64) -> bool {
        x.is_finite() && y.is_finite() && (!self.x || x > 0.) && (!self.y || y > 0.)
    }

    // Assign the nonpositive prefix a common key below any valid window
    // so the binary search still works on the original sorted column.
    fn position(self, x: f64) -> f64 {
        scaled(x, self.x)
    }
}

fn scaled(value: f64, log: bool) -> f64 {
    if !log {
        value
    } else if value > 0. {
        crate::math::log10(value)
    } else {
        f64::NEG_INFINITY
    }
}

/// The horizontal resolution of the plot area, excluding margins.
#[derive(Debug, Clone, Copy)]
pub enum Resolution {
    /// The current width on screen.
    Screen {
        /// Width in device pixels.
        columns: u32,
    },
    /// An export has its own resolution, independent of the screen.
    Export {
        /// Width in points (72 per inch).
        width_pt: f64,
        /// Requested dots per inch.
        dpi: u32,
    },
}

impl Resolution {
    fn columns(self) -> Result<u32, LineError> {
        match self {
            Self::Screen { columns } if columns > 0 => Ok(columns),
            Self::Export { width_pt, dpi } => {
                let count = (width_pt * f64::from(dpi) / 72.0).ceil();
                if (1.0..=f64::from(u32::MAX)).contains(&count) {
                    Ok(count as u32)
                } else {
                    Err(LineError::InvalidResolution)
                }
            }
            _ => Err(LineError::InvalidResolution),
        }
    }
}

/// Why a line cannot be selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineError {
    /// The x and y arrays must have the same length (E5003).
    LengthMismatch,
    /// Column selection cannot represent a line that doubles back in x.
    UnsortedX,
    /// The limits must be finite and strictly increasing.
    InvalidRange,
    /// The plot must span between one and u32::MAX columns.
    InvalidResolution,
}

/// Keep one selector per plotted y series. Dropping it frees the pyramid.
/// Use shared handles from the store to keep a selector between requests.
/// Rebuild it when either input changes. Short-lived callers may borrow both arrays.
#[derive(Debug)]
pub struct LineTrace<A> {
    x: A,
    y: A,
    pyramid: Option<Pyramid>,
}

impl<A: Deref<Target = NumericArray>> LineTrace<A> {
    /// Check that x and y can be plotted together, without sorting the data.
    pub fn new(x: A, y: A) -> Result<Self, LineError> {
        if x.len() != y.len() {
            return Err(LineError::LengthMismatch);
        }
        if x.order() == Order::Unsorted {
            return Err(LineError::UnsortedX);
        }
        Ok(Self {
            x,
            y,
            pyramid: None,
        })
    }

    /// Select samples in data coordinates for the inclusive x range.
    /// Keep one neighbor beyond each edge. A pair of NaNs breaks the line.
    pub fn select(
        &mut self,
        min: f64,
        max: f64,
        resolution: Resolution,
    ) -> Result<Vec<[f64; 2]>, LineError> {
        self.select_relative(min, max, resolution, 0.0)
    }

    /// Select and return points with x measured from an origin. Compare in
    /// these coordinates so a narrow view does not round to a single instant
    /// when added to a large time stamp.
    pub fn select_relative(
        &mut self,
        min: f64,
        max: f64,
        resolution: Resolution,
        origin: f64,
    ) -> Result<Vec<[f64; 2]>, LineError> {
        self.select_scaled(min, max, resolution, origin, LogAxes::default())
    }

    /// Select by screen position, using log10(x - origin) for log x.
    /// Return unscaled pairs [x - origin, y] and keep the original pyramid.
    pub fn select_scaled(
        &mut self,
        min: f64,
        max: f64,
        resolution: Resolution,
        origin: f64,
        axes: LogAxes,
    ) -> Result<Vec<[f64; 2]>, LineError> {
        if !origin.is_finite() || !min.is_finite() || !max.is_finite() || min >= max {
            return Err(LineError::InvalidRange);
        }
        let columns = resolution.columns()?;
        let (x, y) = (self.x.values(), self.y.values());
        let start = partition(x, |x| axes.position(x - origin) < min).saturating_sub(1);
        let end = (partition(x, |x| axes.position(x - origin) <= max) + 1).min(x.len());
        let mut selection = Selection {
            x,
            y,
            origin,
            axes,
            min,
            max,
            columns,
            column: -1,
            run: None,
            broken: false,
            middle: None,
            points: Vec::new(),
        };
        let levels = self.pyramid.get_or_insert_with(|| build(&self.x, y));
        if levels.is_empty() {
            selection.scan(start..end);
        } else {
            selection.visit(levels, 0, start..end);
        }
        selection.finish_column();
        Ok(selection.points)
    }
}

// The key of a missing x is the preceding x, or -infinity at the start.
// All keys before lo already satisfy the predicate.
fn partition(x: &[f64], before: impl Fn(f64) -> bool) -> usize {
    let (mut lo, mut hi) = (0, x.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let mut key = mid;
        while key > lo && x[key].is_nan() {
            key -= 1;
        }
        if x[key].is_nan() || before(x[key]) {
            lo = mid + 1;
        } else {
            hi = key;
        }
    }
    lo
}

#[derive(Debug, Clone, Copy)]
struct Extrema {
    low: usize,
    high: usize,
}

impl Extrema {
    fn sample(index: usize) -> Self {
        Self {
            low: index,
            high: index,
        }
    }

    // Blocks arrive in index order. Strict comparisons keep the first tie.
    fn append(&mut self, next: Self, y: &[f64]) {
        if y[next.low] < y[self.low] {
            self.low = next.low;
        }
        if y[next.high] > y[self.high] {
            self.high = next.high;
        }
    }

    fn ordered(self) -> [usize; 2] {
        [self.low.min(self.high), self.low.max(self.high)]
    }
}

const BLOCK: usize = 16;
// A missing entry marks a block that contains a break. Indices suffice
// because the original values are available throughout the trace's lifetime.
type Pyramid = Vec<Vec<Option<Extrema>>>;

// Keep the current values as well as their indices. Looking them up
// after every comparison makes each load depend on the previous one.
#[inline]
fn leaf(y: &[f64], start: usize) -> Option<Extrema> {
    let mut low = y[0];
    let mut high = y[0];
    let mut indices = Extrema::sample(start);
    if low.is_nan() {
        return None;
    }
    for (i, &v) in y.iter().enumerate().skip(1) {
        if v.is_nan() {
            return None;
        }
        if v < low {
            low = v;
            indices.low = start + i;
        } else if v > high {
            high = v;
            indices.high = start + i;
        }
    }
    Some(indices)
}

fn build(x: &NumericArray, y: &[f64]) -> Pyramid {
    if y.len() < BLOCK {
        return Vec::new();
    }
    // The order check has already visited every x. A gap-free x column
    // need not be read again when another y series becomes visible.
    let leaves: Vec<_> = if x.order() == Order::Ascending {
        let (full, tail) = y.as_chunks::<BLOCK>();
        let mut out = Vec::with_capacity(y.len().div_ceil(BLOCK));
        for (i, ys) in full.iter().enumerate() {
            let start = i * BLOCK;
            // Flat runs need only the first index. NaN never equals
            // itself, so a break anywhere takes the regular path.
            if ys[1..].iter().all(|&v| v == ys[0]) {
                out.push(Some(Extrema::sample(start)));
            } else {
                out.push(leaf(ys, start));
            }
        }
        if !tail.is_empty() {
            out.push(leaf(tail, full.len() * BLOCK));
        }
        out
    } else {
        x.values()
            .chunks(BLOCK)
            .zip(y.chunks(BLOCK))
            .enumerate()
            .map(|(i, (xs, ys))| {
                if xs.iter().any(|v| v.is_nan()) {
                    None
                } else {
                    leaf(ys, i * BLOCK)
                }
            })
            .collect()
    };
    // Scan the visible range when most leaves contain a break.
    if leaves.iter().filter(|b| b.is_none()).count() > leaves.len() / 2 {
        return Vec::new();
    }
    let mut levels = vec![leaves];
    while let Some(level) = levels.last()
        && level.len() > 1
    {
        let next = level
            .chunks(2)
            .map(|pair| {
                let mut parent = pair[0]?;
                if pair.len() == 2 {
                    parent.append(pair[1]?, y);
                }
                Some(parent)
            })
            .collect();
        levels.push(next);
    }
    levels
}

// One unbroken run of samples in a column.
struct Run {
    first: usize,
    last: usize,
    extrema: Extrema,
}

struct Selection<'a> {
    x: &'a [f64],
    y: &'a [f64],
    origin: f64,
    axes: LogAxes,
    min: f64,
    max: f64,
    columns: u32,
    column: i64,
    run: Option<Run>,
    broken: bool,
    middle: Option<Extrema>,
    points: Vec<[f64; 2]>,
}

impl Selection<'_> {
    // Each outside neighbor has a column of its own.
    fn column_of(&self, x: f64) -> i64 {
        let x = self.axes.position(x - self.origin);
        if x < self.min {
            return -1;
        }
        if x > self.max {
            return i64::from(self.columns);
        }
        // Multiply before dividing to keep exact integer column boundaries.
        // Use a single formula across the range, even for extreme spans.
        let width = f64::from(self.columns);
        let span = self.max - self.min;
        let position = if span.is_infinite() {
            (x * 0.5 - self.min * 0.5) / (self.max * 0.5 - self.min * 0.5) * width
        } else if (span * width).is_infinite() {
            (x - self.min) / span * width
        } else {
            (x - self.min) * width / span
        };
        (position as i64).min(i64::from(self.columns - 1))
    }

    // Log scales preserve order. A block without NaNs is drawable in full
    // if its two x endpoints and both y extrema are drawable.
    fn drawable(&self, x: usize, y: usize) -> bool {
        if self.axes == LogAxes::default() {
            !self.x[x].is_nan() && !self.y[y].is_nan()
        } else {
            self.axes.visible(self.x[x] - self.origin, self.y[y])
        }
    }

    // Visit blocks from left to right. A complete block in one column can
    // contribute its four samples at once unless it contains a break.
    fn visit(&mut self, levels: &[Vec<Option<Extrema>>], index: usize, visible: Range<usize>) {
        let span = BLOCK << (levels.len() - 1);
        let start = index * span;
        let end = (start + span).min(self.x.len());
        if start >= visible.end || end <= visible.start {
            return;
        }
        let (blocks, children) = levels.split_last().unwrap();
        if visible.start <= start
            && end <= visible.end
            && let Some(extrema) = blocks[index]
        {
            if self.axes.y && self.y[extrema.high] <= 0. {
                // A run of gaps only changes the first and last columns.
                self.move_to(self.x[start]);
                self.gap();
                self.move_to(self.x[end - 1]);
                self.gap();
                return;
            }
            if self.drawable(start, extrema.low)
                && self.drawable(end - 1, extrema.high)
                && self.column_of(self.x[start]) == self.column_of(self.x[end - 1])
            {
                self.move_to(self.x[start]);
                self.include(start, end - 1, extrema);
                return;
            }
        }
        if children.is_empty() {
            self.scan(start.max(visible.start)..end.min(visible.end));
        } else {
            self.visit(children, index * 2, visible.clone());
            self.visit(children, index * 2 + 1, visible);
        }
    }

    fn scan(&mut self, range: Range<usize>) {
        for i in range {
            if !self.x[i].is_nan() {
                self.move_to(self.x[i]);
            }
            if !self.drawable(i, i) {
                self.gap();
            } else {
                self.include(i, i, Extrema::sample(i));
            }
        }
    }

    fn move_to(&mut self, x: f64) {
        let column = self.column_of(x);
        if column != self.column {
            self.finish_column();
            self.column = column;
        }
    }

    fn include(&mut self, first: usize, last: usize, extrema: Extrema) {
        if let Some(run) = &mut self.run {
            run.last = last;
            run.extrema.append(extrema, self.y);
        } else {
            self.run = Some(Run {
                first,
                last,
                extrema,
            });
        }
    }

    fn gap(&mut self) {
        if !self.broken {
            self.emit_run();
            self.pen_up();
            self.broken = true;
        } else if let Some(run) = self.run.take() {
            // Collapse all runs between the first and last break to one extent.
            if let Some(middle) = &mut self.middle {
                middle.append(run.extrema, self.y);
            } else {
                self.middle = Some(run.extrema);
            }
        }
    }

    fn finish_column(&mut self) {
        if let Some(middle) = self.middle.take() {
            self.emit(middle.ordered());
            self.pen_up();
        }
        self.emit_run();
        self.broken = false;
    }

    fn pen_up(&mut self) {
        if self.points.last().is_some_and(|p| !p[0].is_nan()) {
            self.points.push([f64::NAN; 2]);
        }
    }

    fn emit_run(&mut self) {
        if let Some(run) = self.run.take() {
            let [a, b] = run.extrema.ordered();
            self.emit([run.first, a, b, run.last]);
        }
    }

    fn emit<const N: usize>(&mut self, indices: [usize; N]) {
        let mut previous = None;
        for i in indices {
            if previous != Some(i) {
                self.points.push([self.x[i] - self.origin, self.y[i]]);
                previous = Some(i);
            }
        }
    }
}

#[cfg(test)]
mod tests;
