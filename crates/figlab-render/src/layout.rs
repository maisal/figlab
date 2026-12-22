use figlab_core::math::log10;
use figlab_draw::{Figure, GlyphRun, PlotArea, Stroke, StrokeKind};
use figlab_graph::Graph;

use crate::{RenderError, TextError, TextShaper, axis::Range, calendar};

const AXIS_WIDTH: f64 = 0.75;
// The visible 3.5 pt starts at the inner edge of the axis stroke.
const TICK_LENGTH: f64 = 3.5 + AXIS_WIDTH / 2.0;
const LABEL_GAP: f64 = 3.0;
const TITLE_GAP: f64 = 4.0;
const PADDING: f64 = 3.0;

/// Lay out the saved figure from prepared xy samples in visible trace order.
/// The caller chooses screen or export point selection before layout.
/// A non-finite coordinate in either column breaks the line.
pub fn layout(
    graph: &Graph,
    lines: &[&[[f64; 2]]],
    shaper: &TextShaper,
) -> Result<Figure, RenderError> {
    layout_defined(graph, lines, shaper).map(|(figure, _)| figure)
}

/// Return the stored figure and the effective limits used to place fit curves.
pub fn layout_defined(
    graph: &Graph,
    lines: &[&[[f64; 2]]],
    shaper: &TextShaper,
) -> Result<(Figure, [f64; 4]), RenderError> {
    let visible = graph.visible_only();
    let logs = graph.axes.logs();
    let bounds = graph.axes.bounds();
    let result = layout_scaled(
        &visible,
        lines,
        shaper,
        bounds.as_slice().as_flattened(),
        logs,
    );
    // With a hidden positive trace a log plot can have no drawable points.
    match result {
        Err(RenderError::NoLogData) if visible.traces().len() < graph.traces().len() => {
            if graph
                .axes
                .bars
                .as_ref()
                .is_some_and(|bars| bars.labels().is_some())
            {
                // Category ticks stay in place when no bars are visible.
                let empty = vec![&[][..]; lines.len()];
                layout_scaled(&visible, &empty, shaper, &[], logs)
            } else {
                layout_scaled(&visible, lines, shaper, &[0., 1., 0., 1.], logs)
            }
        }
        other => other,
    }
}

/// Lay out a temporary view and return its effective data bounds.
/// An empty slice uses automatic ranges. Otherwise pass
/// `[x_min, x_max, y_min, y_max]` with two finite, increasing ranges.
pub fn layout_view(
    graph: &Graph,
    lines: &[&[[f64; 2]]],
    shaper: &TextShaper,
    view: &[f64],
) -> Result<(Figure, [f64; 4]), RenderError> {
    layout_scaled(graph, lines, shaper, view, [false; 2])
}

/// Lay out a temporary view with optional log scales for x and y.
/// Pass original samples. View bounds on each log axis are in log10 units.
pub fn layout_scaled(
    graph: &Graph,
    lines: &[&[[f64; 2]]],
    shaper: &TextShaper,
    view: &[f64],
    logs: [bool; 2],
) -> Result<(Figure, [f64; 4]), RenderError> {
    if graph.traces().len() != lines.len() {
        return Err(RenderError::TraceCount);
    }
    let bars = crate::bars::Chart::prepare(graph, lines, logs, view)?;
    let origin = graph.axes.x_time_origin.filter(|_| !logs[0]);
    // Apply the scale before range selection and clipping. A nonpositive
    // coordinate becomes a break, just like a missing sample.
    let (scaled, slices);
    let lines = if bars.is_some() || logs == [false; 2] {
        lines
    } else {
        let scale = |v, log| if log { log10(v) } else { v };
        scaled = lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|&[x, y]| [scale(x, logs[0]), scale(y, logs[1])])
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        slices = scaled.iter().map(Vec::as_slice).collect::<Vec<_>>();
        &slices
    };
    let [x_range, y_range] = match *view {
        [] => match &bars {
            Some(chart) => chart.ranges(),
            None => Range::xy(lines, logs, origin.is_some())?,
        },
        [x0, x1, y0, y1] if x0 < x1 && y0 < y1 && view.iter().all(|n| n.is_finite()) => {
            [Range { min: x0, max: x1 }, Range { min: y0, max: y1 }]
        }
        _ => return Err(RenderError::InvalidView),
    };
    let effective = [x_range.min, x_range.max, y_range.min, y_range.max];
    let width = graph.size.plot_width.pt();
    let height = graph.size.plot_height.pt();
    let tick_size = graph.font.tick_size.pt();

    // Work relative to the plot first. Measure the labels before choosing
    // the page size, so the graph keeps its requested interior dimensions.
    let mut strokes = vec![Stroke {
        kind: StrokeKind::Axis,
        rgb: [0; 3],
        width_pt: AXIS_WIDTH,
        points: vec![[0.0, 0.0], [0.0, height], [width, height]],
    }];
    let mut runs = Vec::new();
    let mut bounds = Bounds {
        left: 0.0,
        top: 0.0,
        right: width,
        bottom: height,
    };
    for (offset, mut run) in ticks(y_range, height, tick_size, shaper, true, logs[1], None)? {
        let y = height - offset;
        strokes.push(tick([0.0, y], [TICK_LENGTH.min(width), y]));
        run.x_pt = -LABEL_GAP - run.width_pt;
        run.y_pt = y + (run.ascent_pt - run.descent_pt) / 2.0;
        bounds.include(&run);
        runs.push(run);
    }
    // Leave room for a tick label centered on the lower left corner.
    let row_top = bounds.bottom + LABEL_GAP;
    if let Some(labels) = bars.as_ref().and_then(|chart| chart.categories()) {
        for run in crate::bars::ticks(labels, width, row_top, tick_size, shaper)? {
            bounds.include(&run);
            runs.push(run);
        }
    } else {
        for (x, mut run) in ticks(x_range, width, tick_size, shaper, false, logs[0], origin)? {
            strokes.push(tick([x, height], [x, height - TICK_LENGTH.min(height)]));
            run.x_pt = x - run.width_pt / 2.0;
            run.y_pt = row_top + run.ascent_pt;
            bounds.include(&run);
            runs.push(run);
        }
    }
    let size = graph.font.size.pt();
    // Anchor both titles to the tick labels, even if a title is much
    // wider than the plot. Move the left title up only to avoid a clash.
    let tick_left = bounds.left;
    let mut left_title_limit = f64::INFINITY;
    let mut title = graph.axes.bottom.label.clone();
    if let Some(origin) = origin
        && let Some(first) = calendar::day(origin, x_range.min)
        && calendar::day(origin, x_range.max).as_ref() == Some(&first)
    {
        title = if title.is_empty() {
            first
        } else {
            format!("{title} ({first})")
        };
    }
    if !title.is_empty() {
        let mut run = shaper.shape(&title, size)?;
        run.x_pt = (width - run.width_pt) / 2.0;
        run.y_pt = bounds.bottom + TITLE_GAP + run.ascent_pt;
        if run.x_pt < tick_left {
            left_title_limit = bounds.bottom;
        }
        bounds.include(&run);
        runs.push(run);
    }
    if !graph.axes.left.label.is_empty() {
        let mut run = shaper.shape(&graph.axes.left.label, size)?;
        run.rotation_deg = -90.0;
        run.x_pt = tick_left - TITLE_GAP - run.descent_pt;
        run.y_pt = ((height + run.width_pt) / 2.0).min(left_title_limit);
        bounds.include(&run);
        runs.push(run);
    }

    let page_width = bounds.right - bounds.left + 2.0 * PADDING;
    let page_height = bounds.bottom - bounds.top + 2.0 * PADDING;
    if !page_width.is_finite() || !page_height.is_finite() {
        return Err(RenderError::InvalidGeometry);
    }
    let x_pt = PADDING - bounds.left;
    let y_pt = PADDING - bounds.top;
    for run in &mut runs {
        run.x_pt += x_pt;
        run.y_pt += y_pt;
    }
    for stroke in &mut strokes {
        for [x, y] in &mut stroke.points {
            *x += x_pt;
            *y += y_pt;
        }
    }
    let plot = PlotArea {
        x_pt,
        y_pt,
        width_pt: width,
        height_pt: height,
    };
    if let Some(chart) = bars {
        chart.draw(graph, [x_range, y_range], plot, &mut strokes);
    } else {
        for (trace, line) in graph.traces().iter().zip(lines) {
            for segment in line.split(|[x, y]| !x.is_finite() || !y.is_finite()) {
                if segment.is_empty() {
                    continue;
                }
                let mut emit = |mut points: Vec<[f64; 2]>| {
                    for [x, y] in &mut points {
                        *x = x_pt + x_range.fraction(*x) * width;
                        *y = y_pt + (1.0 - y_range.fraction(*y)) * height;
                    }
                    strokes.push(Stroke {
                        kind: StrokeKind::Trace,
                        rgb: trace.style.color.0,
                        width_pt: trace.style.width.pt(),
                        points,
                    });
                };
                if view.is_empty() {
                    emit(segment.to_vec());
                } else {
                    crate::clip::line(segment, [x_range, y_range], emit);
                }
            }
        }
    }
    let figure = Figure {
        width_pt: page_width,
        height_pt: page_height,
        plot,
        strokes,
        text: shaper.draw_data(runs)?,
    };
    Ok((figure, effective))
}

fn tick(start: [f64; 2], end: [f64; 2]) -> Stroke {
    Stroke {
        kind: StrokeKind::Tick,
        rgb: [0; 3],
        width_pt: AXIS_WIDTH,
        points: vec![start, end],
    }
}

/// Thin crowded ticks at a regular interval. Keep zero when it is a tick.
fn ticks(
    range: Range,
    length: f64,
    size: f64,
    shaper: &TextShaper,
    vertical: bool,
    log: bool,
    origin: Option<i64>,
) -> Result<Vec<(f64, GlyphRun)>, TextError> {
    let mut candidates = Vec::new();
    let mut anchor = 0;
    let values = match origin {
        Some(origin) => calendar::ticks(origin, range.min, range.max),
        None if log => range.log_ticks(),
        None => range.ticks(),
    };
    for (fraction, text) in values {
        if origin.is_none() && fraction == range.fraction(0.0) {
            anchor = candidates.len();
        }
        let run = shaper.shape(&text, size)?;
        let half = if vertical {
            run.ascent_pt + run.descent_pt
        } else {
            run.width_pt
        } / 2.0;
        let offset = fraction * length;
        candidates.push((offset, half, run));
    }
    let mut stride = 1;
    while stride < candidates.len() {
        let mut end = f64::NEG_INFINITY;
        let fits =
            candidates
                .iter()
                .skip(anchor % stride)
                .step_by(stride)
                .all(|(offset, half, _)| {
                    let clear = offset - half >= end;
                    end = offset + half + LABEL_GAP;
                    clear
                });
        if fits {
            break;
        }
        stride += 1;
    }
    Ok(candidates
        .into_iter()
        .skip(anchor % stride)
        .step_by(stride)
        .map(|(offset, _, run)| (offset, run))
        .collect())
}

struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Bounds {
    fn include(&mut self, run: &GlyphRun) {
        let (x, y) = (run.x_pt, run.y_pt);
        let (left, top, right, bottom) = if run.rotation_deg == -90.0 {
            (x - run.ascent_pt, y - run.width_pt, x + run.descent_pt, y)
        } else {
            (x, y - run.ascent_pt, x + run.width_pt, y + run.descent_pt)
        };
        self.left = self.left.min(left);
        self.top = self.top.min(top);
        self.right = self.right.max(right);
        self.bottom = self.bottom.max(bottom);
    }
}
