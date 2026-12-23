//! Prepare axis options before resolving the graph. Apply the complete edit
//! to a snapshot, so a failed lookup or validation cannot commit half a view.

use super::{RunError, string, unsupported, word};
use crate::{bars, functions::Functions, points::time_origin};
use figlab_core::store::Store;
use figlab_graph::{Axes, AxisRange, Graph, GraphError, Name, Scale};
use figlab_lang::{
    checker::literal_number,
    lexer::{Position, Token},
    parser::{ExprId, ExprKind, NamedValue, Parsed},
};

pub(crate) enum Axis {
    Single {
        bottom: bool,
        label: Option<String>,
        time: Option<(bool, Position)>,
        order: Option<ExprId>,
        restricted: Option<(Position, Position)>,
    },
    View {
        xscale: Scale,
        yscale: Scale,
        xlimits: AxisRange,
        ylimits: AxisRange,
        hidden: Vec<(Name, Position)>,
        scale_at: Position,
        limits_at: Position,
    },
}

pub(super) fn prepare(
    file: &Parsed<'_>,
    position: Token<'_>,
    options: &[NamedValue<'_>],
) -> Result<Axis, RunError> {
    match position.text {
        "both" => view(file, options),
        "bottom" | "left" => {
            let mut label = None;
            let mut time = None;
            let mut order = None;
            let mut restricted = None;
            for option in options {
                let expr = &file[option.value];
                let invalid = || unsupported(option.name.start, option.name.text);
                match option.name.text {
                    "label" => label = Some(string(expr).ok_or_else(invalid)?),
                    "order" if position.text == "bottom" => order = Some(option.value),
                    "order" => {
                        return Err(RunError::new(
                            "E4005",
                            option.name.start,
                            "order requires the bottom axis",
                        ));
                    }
                    "scale"
                        if position.text == "bottom"
                            && word(expr).is_some_and(|t| t.text == "log") =>
                    {
                        restricted = Some((option.name.start, expr.start));
                        break;
                    }
                    "range"
                        if position.text == "bottom"
                            && matches!(expr.kind, ExprKind::Range { .. }) =>
                    {
                        restricted = Some((option.name.start, expr.start));
                        break;
                    }
                    "time" => {
                        time = Some((
                            word(expr).ok_or_else(invalid)?.text == "calendar",
                            expr.start,
                        ))
                    }
                    _ => return Err(invalid()),
                }
            }
            Ok(Axis::Single {
                bottom: position.text == "bottom",
                label,
                time,
                order,
                restricted,
            })
        }
        _ => Err(unsupported(position.start, position.text)),
    }
}

fn view(file: &Parsed<'_>, options: &[NamedValue<'_>]) -> Result<Axis, RunError> {
    // check_arguments requires all five options and checks the interval pair.
    let get = |key: &str| {
        options
            .iter()
            .find(|o| o.name.text == key)
            .expect("checked view option")
    };
    let scale = |key: &str| {
        let option = get(key);
        match word(&file[option.value]).map(|t| t.text) {
            Some("linear") => Ok(Scale::Linear),
            Some("log") => Ok(Scale::Log),
            _ => Err(unsupported(option.name.start, key)),
        }
    };
    let limits = |key: &str| {
        let option = get(key);
        let expr = &file[option.value];
        let invalid = || unsupported(option.name.start, key);
        if word(expr).is_some_and(|t| t.text == "auto") {
            return Ok(AxisRange::default());
        }
        let ExprKind::Range {
            first: Some(lo),
            last: Some(hi),
        } = expr.kind
        else {
            return Err(invalid());
        };
        Ok(AxisRange::Fixed([
            literal_number(file, lo).ok_or_else(invalid)?,
            literal_number(file, hi).ok_or_else(invalid)?,
        ]))
    };
    let invalid = || unsupported(get("hidden").name.start, "hidden");
    let ExprKind::List(items) = &file[get("hidden").value].kind else {
        return Err(invalid());
    };
    let mut hidden = Vec::with_capacity(items.len());
    for &id in items {
        let expr = &file[id];
        let name = Name::new(&string(expr).ok_or_else(invalid)?)
            .map_err(|e| RunError::graph(expr.start, e))?;
        hidden.push((name, expr.start));
    }
    Ok(Axis::View {
        xscale: scale("xscale")?,
        yscale: scale("yscale")?,
        xlimits: limits("xlimits")?,
        ylimits: limits("ylimits")?,
        hidden,
        scale_at: file[get("xscale").value].start,
        limits_at: file[get("xlimits").value].start,
    })
}

impl Axis {
    pub(crate) fn update(
        self,
        target: Result<Graph, RunError>,
        store: &Store,
        file: &Parsed<'_>,
        functions: &Functions<'_>,
    ) -> Result<Graph, RunError> {
        // Unsupported options take precedence over name lookup. A known
        // category axis gives the more specific diagnostic at the value.
        if let Self::Single {
            restricted: Some((option, at)),
            ..
        } = self
        {
            if target.as_ref().is_ok_and(|graph| {
                graph
                    .axes
                    .bars
                    .as_ref()
                    .is_some_and(|b| b.labels().is_some())
            }) {
                return Err(RunError::new(
                    "E5010",
                    at,
                    "a category axis cannot take log scale or a coordinate range",
                ));
            }
            return Err(unsupported(option, "single-axis ranges or scales"));
        }
        let mut graph = target?;
        match self {
            Self::Single {
                bottom,
                label,
                time,
                order,
                ..
            } => {
                if let Some(id) = order {
                    bars::set_order(&mut graph, store, file, functions, id)?;
                }
                if let Some((calendar, at)) = time {
                    let invalid = || {
                        RunError::new(
                            "E4005",
                            at,
                            "time requires a date-time X column with a valid origin",
                        )
                    };
                    let x = graph.traces().first().ok_or_else(invalid)?.x.as_str();
                    let origin = time_origin(store, x).ok_or_else(invalid)?;
                    if graph.axes.bars.is_some()
                        || graph.traces().iter().any(|trace| trace.x.as_str() != x)
                    {
                        return Err(invalid());
                    }
                    if calendar && graph.axes.bottom.scale == Scale::Log {
                        return Err(RunError::new("E4005", at, "a calendar axis must be linear"));
                    }
                    let calendar_origin = if calendar {
                        Some(Axes::calendar_origin(origin).ok_or_else(invalid)?)
                    } else {
                        None
                    };
                    let leaf = x.rsplit('.').next().unwrap();
                    graph.axes.bottom.label = if calendar {
                        leaf.to_owned()
                    } else {
                        format!("{leaf} (elapsed s)")
                    };
                    graph.axes.x_time_origin = calendar_origin;
                }
                if let Some(text) = label {
                    if bottom {
                        graph.axes.bottom.label = text;
                    } else {
                        graph.axes.left.label = text;
                    }
                }
            }
            Self::View {
                xscale,
                yscale,
                xlimits,
                ylimits,
                hidden,
                scale_at,
                limits_at,
            } => {
                if graph
                    .axes
                    .bars
                    .as_ref()
                    .is_some_and(|bars| bars.labels().is_some())
                {
                    if xscale == Scale::Log {
                        return Err(RunError::new(
                            "E5010",
                            scale_at,
                            "a category axis cannot use log scale",
                        ));
                    }
                    if matches!(xlimits, AxisRange::Fixed(_)) {
                        return Err(RunError::new(
                            "E5010",
                            limits_at,
                            "a category axis cannot take a range",
                        ));
                    }
                }
                if graph.axes.x_time_origin.is_some() && xscale == Scale::Log {
                    return Err(RunError::new(
                        "E4005",
                        scale_at,
                        "a calendar axis must be linear",
                    ));
                }
                graph
                    .set_hidden(hidden.iter().map(|(id, _)| id))
                    .map_err(|error| {
                        let at = hidden
                            .iter()
                            .find(
                                |(id, _)| matches!(&error, GraphError::Undefined(name) if id == name),
                            )
                            .expect("missing trace")
                            .1;
                        RunError::graph(at, error)
                    })?;
                graph.axes.bottom.scale = xscale;
                graph.axes.bottom.range = xlimits;
                graph.axes.left.scale = yscale;
                graph.axes.left.range = ylimits;
            }
        }
        Ok(graph)
    }
}
