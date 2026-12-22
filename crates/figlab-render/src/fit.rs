//! Draw a fitted curve in the data window. Fit results do not move the axes.
use crate::{RenderError, axis::Range, clip};
use figlab_core::math::log10;
use figlab_draw::{Figure, Stroke, StrokeKind};

/// Add packed model samples to an existing screen or export layout.
/// Values are in input units, while bounds are in plot coordinates.
pub fn draw_fit(
    figure: &mut Figure,
    points: &[f64],
    [x0, x1, y0, y1]: [f64; 4],
    logs: [bool; 2],
) -> Result<(), RenderError> {
    let (pairs, remainder) = points.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(RenderError::InvalidGeometry);
    }
    let x_range = Range { min: x0, max: x1 };
    let y_range = Range { min: y0, max: y1 };
    let plot = &figure.plot;
    let scale = |v, log| if log { log10(v) } else { v };
    let curve: Vec<_> = pairs
        .iter()
        .map(|&[x, y]| [scale(x, logs[0]), scale(y, logs[1])])
        .collect();
    for segment in curve.split(|[x, y]| !x.is_finite() || !y.is_finite()) {
        if segment.len() < 2 {
            continue;
        }
        clip::line(segment, [x_range, y_range], |mut points| {
            for [x, y] in &mut points {
                *x = plot.x_pt + x_range.fraction(*x) * plot.width_pt;
                *y = plot.y_pt + (1. - y_range.fraction(*y)) * plot.height_pt;
            }
            figure.strokes.push(Stroke {
                kind: StrokeKind::Trace,
                rgb: [190, 48, 80],
                width_pt: 1.25,
                points,
            });
        });
    }
    Ok(())
}
