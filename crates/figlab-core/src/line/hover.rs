//! Find an original sample in the current screen view (spec.md 12.3.2).

use super::{BLOCK, Extrema, LineTrace, LogAxes, NumericArray, partition, scaled};
use std::ops::Deref;

const RADIUS: f64 = 8.;

/// A cursor position and the effective ranges used to draw the plot.
#[derive(Clone, Copy, Debug)]
pub struct HoverQuery {
    bounds: [f64; 4],
    size: [f64; 2],
    cursor: [f64; 2],
    axes: LogAxes,
    unified: bool,
}

/// One visible sample before decimation, with its plot-relative position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverPoint {
    /// Original zero-based sample index, including missing samples.
    pub index: usize,
    /// Original x and y values. A date-time retains its epoch seconds.
    pub values: [f64; 2],
    /// CSS pixels from the top left of the plot.
    pub pixels: [f64; 2],
    /// Squared distance in CSS pixels. Unified mode uses only the x distance.
    pub distance_squared: f64,
}

impl HoverPoint {
    /// Whether this sample triggers a tooltip.
    pub fn nearby(&self) -> bool {
        self.distance_squared <= RADIUS * RADIUS
    }
}

impl HoverQuery {
    /// Bounds are [xmin, xmax, ymin, ymax] in plot units, including log10
    /// on a log axis. Size and cursor use CSS pixels relative to the plot.
    pub fn new(
        bounds: [f64; 4],
        size: [f64; 2],
        cursor: [f64; 2],
        axes: LogAxes,
        unified: bool,
    ) -> Option<Self> {
        if bounds[0] >= bounds[1]
            || bounds[2] >= bounds[3]
            || !bounds.iter().chain(&cursor).all(|v| v.is_finite())
            || !size.iter().all(|v| v.is_finite() && *v > 0.)
        {
            return None;
        }
        Some(Self {
            bounds,
            size,
            cursor,
            axes,
            unified,
        })
    }

    /// Whether to return the nearest x in every visible series.
    pub fn unified(&self) -> bool {
        self.unified
    }

    /// Hit test the same clipped rectangles as the renderer. Unified mode
    /// selects all bars of the same row, even when grouped side by side.
    pub fn bars(
        &self,
        layout: crate::aggregate::bars::Arrangement,
        lines: &[&[[f64; 2]]],
    ) -> Option<Vec<(usize, HoverPoint)>> {
        let [x0, x1, y0, y1] = self.bounds;
        let [cx, cy] = self.cursor;
        let project = |bar: crate::aggregate::bars::Bar| {
            let [left, right] = bar.x;
            let [base, tip] = bar.y;
            if left >= x1 || right <= x0 || base.max(tip) < y0 || base.min(tip) > y1 {
                return None;
            }
            let l = self.px(left.max(x0));
            let r = self.px(right.min(x1));
            let bottom = self.py(base.clamp(y0, y1));
            let top = self.py(tip.clamp(y0, y1));
            let dx = cx - cx.clamp(l, r);
            let dy = if self.unified {
                0.
            } else {
                cy - cy.clamp(top.min(bottom), top.max(bottom))
            };
            Some((
                bar.series,
                HoverPoint {
                    index: bar.index,
                    values: lines[bar.series][bar.index],
                    pixels: [l.midpoint(r), top],
                    distance_squared: dx * dx + dy * dy,
                },
            ))
        };
        let mut best: Option<(usize, HoverPoint)> = None;
        layout.visit(lines, self.axes, |bar| {
            if let Some(hit) = project(bar)
                && hit.1.nearby()
                && best.is_none_or(|(_, p)| hit.1.distance_squared < p.distance_squared)
            {
                best = Some(hit);
            }
        })?;
        let Some(nearest) = best else {
            return Some(Vec::new());
        };
        if !self.unified {
            return Some(vec![nearest]);
        }
        let mut hits = Vec::new();
        layout.visit(lines, self.axes, |bar| {
            if bar.index == nearest.1.index
                && let Some(hit) = project(bar)
            {
                hits.push(hit);
            }
        })?;
        Some(hits)
    }

    /// The same visible area, independent of the pointer and pixel size.
    pub fn same_view(&self, other: &Self) -> bool {
        self.bounds == other.bounds && self.axes == other.axes
    }

    fn px(&self, x: f64) -> f64 {
        fraction(x, self.bounds[0], self.bounds[1]) * self.size[0]
    }

    fn py(&self, y: f64) -> f64 {
        (1. - fraction(y, self.bounds[2], self.bounds[3])) * self.size[1]
    }
}

// Match the render module's axis fractions, even for very wide ranges.
fn fraction(value: f64, min: f64, max: f64) -> f64 {
    let span = max - min;
    if span.is_finite() {
        (value - min) / span
    } else {
        (0.5 * value - 0.5 * min) / (0.5 * max - 0.5 * min)
    }
}

impl<A: Deref<Target = NumericArray>> LineTrace<A> {
    /// Search the original ascending x array. Use the active screen pyramid
    /// if available, without rebuilding it or copying either array.
    pub fn hover(&self, query: &HoverQuery, origin: f64) -> Option<HoverPoint> {
        self.search(query, origin, query.unified)
    }

    /// A single series need not search beyond the tooltip trigger radius.
    pub fn hover_nearby(&self, query: &HoverQuery, origin: f64) -> Option<HoverPoint> {
        self.search(query, origin, false)
    }

    fn search(&self, query: &HoverQuery, origin: f64, wide: bool) -> Option<HoverPoint> {
        if !origin.is_finite() {
            return None;
        }
        let x = self.x.values();
        // Bound the horizontal candidates once. Near the dense edge of a
        // log axis this can save a logarithm for millions of rejected points.
        let horizontal = |x| query.axes.position(x - origin);
        let dx = |sx| query.px(sx) - query.cursor[0];
        let first = partition(x, |v| {
            let sx = horizontal(v);
            sx < query.bounds[0] || (!wide && dx(sx) < -RADIUS)
        });
        let end = partition(x, |v| {
            let sx = horizontal(v);
            sx <= query.bounds[1] && (wide || dx(sx) <= RADIUS)
        });
        if first >= end {
            return None;
        }
        let split = partition(x, |v| dx(horizontal(v)) < 0.);
        let mut search = Search {
            query,
            x,
            y: self.y.values(),
            origin,
            split,
            candidates: first..end,
            best: None,
            limit: if wide { f64::INFINITY } else { RADIUS * RADIUS },
        };
        if let Some(levels) = &self.pyramid
            && !levels.is_empty()
        {
            search.visit(levels, 0);
        } else {
            search.scan(first, end);
        }
        search.best
    }
}

struct Search<'a> {
    query: &'a HoverQuery,
    x: &'a [f64],
    y: &'a [f64],
    origin: f64,
    split: usize,
    candidates: std::ops::Range<usize>,
    limit: f64,
    best: Option<HoverPoint>,
}

impl Search<'_> {
    // A whole block can be ruled out by its rectangle in screen space.
    // Use both y extrema even in unified mode to skip offscreen blocks.
    fn visit(&mut self, levels: &[Vec<Option<Extrema>>], block: usize) {
        let span = BLOCK << (levels.len() - 1);
        let start = block * span;
        if start >= self.candidates.end || start + span <= self.candidates.start {
            return;
        }
        let (blocks, children) = levels.split_last().unwrap();
        let end = (start + span).min(self.candidates.end);
        let offset = start.max(self.candidates.start);
        let q = self.query;
        let [_, _, ymin, ymax] = q.bounds;
        let mut lower = 0.;
        if self.best.is_some() && (end <= self.split || offset >= self.split) {
            let nearest = if end <= self.split { end - 1 } else { offset };
            let x = self.x[nearest];
            if !x.is_nan() {
                let dx = q.px(q.axes.position(x - self.origin)) - q.cursor[0];
                lower = dx * dx;
                if self.skip(lower, offset) {
                    return;
                }
            }
        }
        if let Some(extrema) = blocks[block] {
            let y0 = scaled(self.y[extrema.low], q.axes.y);
            let y1 = scaled(self.y[extrema.high], q.axes.y);
            if y0 > ymax || y1 < ymin {
                return;
            }
            if !q.unified {
                let dy = (q.py(y1) - q.cursor[1]).max(q.cursor[1] - q.py(y0)).max(0.);
                lower += dy * dy;
            }
        }
        if self.skip(lower, offset) {
            return;
        }
        // A signal can jump across the view without a sample in it. Check
        // one level of short y slices before visiting all of their leaves.
        // Keep logarithmic comparisons on the regular path.
        if span == 16 * BLOCK
            && q.unified
            && !q.axes.y
            && self.best.is_none()
            && !self.y[offset..end]
                .iter()
                .any(|&y| (y >= ymin) & (y <= ymax))
        {
            return;
        }
        if children.is_empty() {
            self.scan(offset, end);
        } else {
            let first = usize::from(self.split >= start + span / 2);
            self.visit(children, block * 2 + first);
            self.visit(children, block * 2 + 1 - first);
        }
    }

    fn skip(&self, distance: f64, index: usize) -> bool {
        distance > self.limit
            || (distance == self.limit && self.best.is_some_and(|p| index >= p.index))
    }

    fn scan(&mut self, start: usize, end: usize) {
        let mid = self.split.clamp(start, end);
        self.outward((start..mid).rev());
        self.outward(mid..end);
    }

    // Increasing horizontal distance in both directions lets us stop as
    // soon as even a perfect vertical match would be too far away.
    fn outward(&mut self, indices: impl Iterator<Item = usize>) {
        let q = self.query;
        let [_, _, ymin, ymax] = q.bounds;
        for i in indices {
            let (x, y) = (self.x[i], self.y[i]);
            if x.is_nan() || !y.is_finite() {
                continue;
            }
            let sy = scaled(y, q.axes.y);
            if sy < ymin || sy > ymax {
                continue;
            }
            let py = q.py(sy);
            let dy = if q.unified { 0. } else { py - q.cursor[1] };
            if dy * dy > self.limit {
                continue;
            }
            let px = q.px(q.axes.position(x - self.origin));
            let dx = px - q.cursor[0];
            if dx * dx > self.limit {
                break;
            }
            let distance = dx * dx + dy * dy;
            if !self.skip(distance, i) {
                self.limit = distance;
                self.best = Some(HoverPoint {
                    index: i,
                    values: [x, y],
                    pixels: [px, py],
                    distance_squared: distance,
                });
            }
        }
    }
}
