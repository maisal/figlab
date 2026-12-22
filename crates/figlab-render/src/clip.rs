//! Clip finite line segments in data coordinates before mapping to the page.

use crate::axis::Range;

type Point = [f64; 2];

pub(crate) fn line(samples: &[Point], ranges: [Range; 2], mut emit: impl FnMut(Vec<Point>)) {
    let inside = |p: &Point| (0..2).all(|i| (ranges[i].min..=ranges[i].max).contains(&p[i]));
    if samples.iter().all(inside) {
        emit(samples.to_vec());
        return;
    }
    let mut path = Vec::new();
    for &[a, b] in samples.array_windows() {
        if let Some([start, end]) = clip([a, b], ranges) {
            if path.is_empty() {
                path.push(start);
            }
            if start != end {
                path.push(end);
            }
        }
        // An excursion outside the plot interrupts the stroke, even if the
        // next edge comes back through the same side of the rectangle.
        if !inside(&b) && !path.is_empty() {
            emit(std::mem::take(&mut path));
        }
    }
    if !path.is_empty() {
        emit(path);
    }
}

fn clip(mut edge: [Point; 2], ranges: [Range; 2]) -> Option<[Point; 2]> {
    for (i, Range { min, max }) in ranges.into_iter().enumerate() {
        let [a, b] = edge;
        if (a[i] < min && b[i] < min) || (a[i] > max && b[i] > max) {
            return None;
        }
        for point in &mut edge {
            let bound = point[i].clamp(min, max);
            if bound != point[i] {
                point[i] = bound;
                point[1 - i] = interpolate(a[i], b[i], bound, a[1 - i], b[1 - i]);
            }
        }
    }
    Some(edge)
}

fn interpolate(left: f64, right: f64, at: f64, a: f64, b: f64) -> f64 {
    if at == left {
        return a;
    }
    if at == right {
        return b;
    }
    // Use the nearer end to preserve detail near the visible sample.
    let mid = left.midpoint(right);
    let (x, y, start, end) = if (at <= mid) == (left <= right) {
        (left, right, a, b)
    } else {
        (right, left, b, a)
    };
    // Near zero, subtracting two large endpoints can lose the whole view.
    // The midpoint gives a second origin and keeps opposite extremes finite.
    let (x, y, start, end) = if mid - left == right - mid && (at - mid).abs() < (at - x).abs() {
        (mid, x, a.midpoint(b), start)
    } else {
        (x, y, start, end)
    };
    let t = Range { min: x, max: y }.fraction(at);
    let delta = end - start;
    let value = if delta.is_finite() {
        start + t * delta
    } else {
        // Opposite signs can make the difference overflow.
        start * (1.0 - t) + end * t
    };
    value.clamp(a.min(b), a.max(b))
}
