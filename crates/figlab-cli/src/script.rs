//! Synchronous execution and graph rendering for the CLI and its test host.

use figlab_core::{
    line::{LineError, LogAxes},
    store::Store,
};
use figlab_graph::{Graph, GraphError, Model, Name, Operation, apply};
use figlab_render::{TextShaper, draw_fit, layout_defined, svg};
use figlab_runner::{
    ExportError, Host, Session,
    points::{LineCache, SelectionError, calendar_matches, export_resolution, time_origin},
};
use std::{
    pin::pin,
    task::{Context, Poll, Waker},
};

pub(crate) fn run_sync(
    session: &mut Session,
    host: &mut impl Host,
    bytes: &[u8],
) -> Result<(), figlab_runner::RunError> {
    let mut task = pin!(session.run(host, bytes));
    // The CLI host completes every operation synchronously.
    let Poll::Ready(result) = task.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        unreachable!("a synchronous host never suspends")
    };
    result
}

pub(crate) struct Project {
    pub(crate) model: Model,
    pub(crate) shaper: TextShaper,
}

impl Project {
    pub(crate) fn apply_graph(&mut self, operation: Operation) -> Result<(), GraphError> {
        self.model = apply(&self.model, operation)?.0;
        Ok(())
    }

    pub(crate) fn graph_svg(
        &self,
        graph: &str,
        store: &Store,
        budget: usize,
    ) -> Result<String, ExportError> {
        let Some(graph) = self.model.get(graph) else {
            let name = Name::new(graph).map_err(ExportError::Graph)?;
            return Err(ExportError::Graph(GraphError::Undefined(name)));
        };
        render(graph, store, &self.shaper, budget)
    }
}

fn render(
    graph: &Graph,
    store: &Store,
    shaper: &TextShaper,
    budget: usize,
) -> Result<String, ExportError> {
    if graph.axes.bars.is_some() {
        let prepared = figlab_runner::bars::for_graph(store, graph, budget).map_err(|error| {
            match error.code {
                "E5003" => ExportError::LengthMismatch,
                _ => ExportError::File(error.message.to_owned()),
            }
        })?;
        let mut refreshed = graph.clone();
        refreshed.axes.bars = Some(prepared.settings.clone());
        return figlab_render::layout(&refreshed, &prepared.visible(graph), shaper)
            .and_then(|figure| svg(&figure))
            .map_err(|e| ExportError::File(e.to_string()));
    }
    // Replacing or editing an array can invalidate a saved calendar.
    if !calendar_matches(store, graph, None) {
        return Err(ExportError::InvalidCalendar);
    }
    let paths: Vec<_> = graph
        .traces()
        .iter()
        .filter(|trace| trace.visible)
        .map(|trace| (trace.x.as_str(), trace.y.as_str()))
        .collect();
    let resolution = export_resolution(graph.size.plot_width.pt());
    let [x, y] = graph.axes.logs();
    let range = graph.axes.bounds().map(|[min, max, _, _]| [min, max]);
    let lines = LineCache::default()
        .select_scaled(store, &paths, resolution, range, LogAxes { x, y }, |path| {
            graph
                .axes
                .x_time_origin
                .map(|s| s as f64)
                .or_else(|| time_origin(store, path))
                .unwrap_or_default()
        })
        .map_err(|error| match error {
            SelectionError::Line(LineError::LengthMismatch) => ExportError::LengthMismatch,
            other => ExportError::File(other.to_string()),
        })?;
    let slices: Vec<_> = lines.iter().map(Vec::as_slice).collect();
    let (mut figure, bounds) =
        layout_defined(graph, &slices, shaper).map_err(|e| ExportError::File(e.to_string()))?;
    for folder in graph
        .traces()
        .iter()
        .filter(|t| t.visible)
        .filter_map(|t| t.overlay.as_ref())
    {
        let curve = figlab_core::fit::stored_overlay(store, folder.as_str())
            .map_err(ExportError::Overlay)?;
        draw_fit(&mut figure, &curve, bounds, [x, y])
            .map_err(|e| ExportError::File(e.to_string()))?;
    }
    svg(&figure).map_err(|e| ExportError::File(e.to_string()))
}
