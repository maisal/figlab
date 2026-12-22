//! Turn category rows and histogram bins into the strokes shared by Canvas and SVG.

use crate::{RenderError, TextError, TextShaper, axis::Range};
use figlab_core::{
    aggregate::bars::{Arrangement, Bar},
    line::LogAxes,
    math::log10,
};
use figlab_draw::{GlyphRun, PlotArea, Stroke, StrokeKind};
use figlab_graph::{
    Graph,
    model::{Bars, Mode},
};

pub(super) struct Chart<'a> {
    labels: Option<&'a [String]>,
    bars: Vec<Bar>,
    x: Range,
    y: Range,
}

impl<'a> Chart<'a> {
    pub(super) fn prepare(
        graph: &'a Graph,
        lines: &[&[[f64; 2]]],
        logs: [bool; 2],
        view: &[f64],
    ) -> Result<Option<Self>, RenderError> {
        let settings = graph.axes.bars.as_ref();
        if graph
            .traces()
            .iter()
            .any(|trace| (trace.style.mode == Mode::Bars) != settings.is_some())
        {
            return Err(RenderError::InvalidGeometry);
        }
        let Some(settings) = settings else {
            return Ok(None);
        };
        if graph.axes.x_time_origin.is_some() {
            return Err(RenderError::InvalidGeometry);
        }
        let labels = settings.labels();
        if let Some(labels) = labels {
            if logs[0] {
                return Err(RenderError::CategoryAxis("log scale"));
            }
            if !view.is_empty() {
                return Err(RenderError::CategoryAxis("a coordinate range"));
            }
            if labels.is_empty()
                || lines
                    .iter()
                    .flat_map(|s| s.iter())
                    .any(|&[x, _]| x < 0. || x >= labels.len() as f64 || x.trunc() != x)
            {
                return Err(RenderError::InvalidGeometry);
            }
        }
        let arrangement = match settings {
            Bars::Stack { .. } => Arrangement::Stack,
            Bars::Group { .. } | Bars::Count { .. } => Arrangement::Group,
            Bars::Histogram { width, bins } => {
                if lines.iter().any(|s| s.len() != *bins as usize) {
                    return Err(RenderError::InvalidGeometry);
                }
                Arrangement::Histogram { width: *width }
            }
        };
        let mut bars = Vec::new();
        let mut x = Range {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        };
        let mut y = x;
        arrangement
            .visit(
                lines,
                LogAxes {
                    x: logs[0],
                    y: logs[1],
                },
                |bar| {
                    let [left, right] = bar.x;
                    // A numeric bin may straddle zero on a log axis. Show the part
                    // above zero and leave half a decade below the first center.
                    x.min = x.min.min(if left.is_finite() {
                        left
                    } else {
                        log10(lines[bar.series][bar.index][0]) - 0.5
                    });
                    x.max = x.max.max(right);
                    for edge in bar.y.into_iter().filter(|v| v.is_finite()) {
                        y.min = y.min.min(edge);
                        y.max = y.max.max(edge);
                    }
                    bars.push(bar);
                },
            )
            .ok_or(RenderError::InvalidGeometry)?;
        if bars.is_empty()
            && lines.iter().any(|s| !s.is_empty())
            && logs != [false; 2]
            && view.is_empty()
        {
            return Err(RenderError::NoLogData);
        }
        x = match labels {
            Some(values) => Range {
                min: -0.5,
                max: values.len() as f64 - 0.5,
            },
            None => x.expand(false, logs[0]),
        };
        let mut padded = y.expand(true, logs[1]);
        if !logs[1] && y.max > y.min {
            if y.min == 0. {
                padded.min = 0.;
            }
            if y.max == 0. {
                padded.max = 0.;
            }
        }
        Ok(Some(Self {
            labels,
            bars,
            x,
            y: padded,
        }))
    }

    pub(super) fn ranges(&self) -> [Range; 2] {
        [self.x, self.y]
    }

    pub(super) fn draw(
        &self,
        graph: &Graph,
        [x, y]: [Range; 2],
        plot: PlotArea,
        strokes: &mut Vec<Stroke>,
    ) {
        // A vertical stroke with butt caps fills exactly one clipped bar.
        for bar in &self.bars {
            let [left, right] = bar
                .x
                .map(|edge| x.fraction(edge.clamp(x.min, x.max)) * plot.width_pt);
            let [start, end] = bar.y.map(|edge| {
                plot.y_pt + (1. - y.fraction(edge.clamp(y.min, y.max))) * plot.height_pt
            });
            if left >= right || start == end {
                continue;
            }
            let center = plot.x_pt + left.midpoint(right);
            strokes.push(Stroke {
                kind: StrokeKind::Trace,
                rgb: graph.traces()[bar.series].style.color.0,
                width_pt: right - left,
                points: vec![[center, start], [center, end]],
            });
        }
    }

    pub(super) fn categories(&self) -> Option<&[String]> {
        self.labels
    }
}

/// Keep labels centered under each group. Wrap at a space when possible,
/// otherwise rotate long names. Thin crowded ticks at regular intervals.
pub(super) fn ticks(
    labels: &[String],
    width: f64,
    top: f64,
    size: f64,
    shaper: &TextShaper,
) -> Result<Vec<GlyphRun>, TextError> {
    let step = width / labels.len() as f64;
    let stride = (((size * 1.5) / step).ceil() as usize).max(1);
    let room = (step * stride as f64 - 2.).max(size);
    let mut runs = Vec::new();
    for i in (0..labels.len()).step_by(stride) {
        let x = (i as f64 + 0.5) * step;
        let label = &labels[i];
        let mut run = shaper.shape(label, size)?;
        if run.width_pt > room {
            let split = label
                .match_indices(' ')
                .min_by_key(|(at, _)| at.abs_diff(label.len() / 2));
            if let Some((at, _)) = split {
                let mut rows = [
                    shaper.shape(&label[..at], size)?,
                    shaper.shape(&label[at + 1..], size)?,
                ];
                if rows
                    .iter()
                    .all(|row| row.width_pt > 0. && row.width_pt <= room)
                {
                    let mut y = top;
                    for row in &mut rows {
                        row.x_pt = x - row.width_pt / 2.;
                        row.y_pt = y + row.ascent_pt;
                        y = row.y_pt + row.descent_pt;
                    }
                    runs.extend(rows);
                    continue;
                }
            }
            run.rotation_deg = -90.;
            run.x_pt = x + (run.ascent_pt - run.descent_pt) / 2.;
            run.y_pt = top + run.width_pt;
        } else {
            run.x_pt = x - run.width_pt / 2.;
            run.y_pt = top + run.ascent_pt;
        }
        runs.push(run);
    }
    Ok(runs)
}
