//! Derive a small table of bars in the worker. Keep the original columns
//! untouched, including the row order and any missing values.

use super::{IMPORT_LIMIT, Samples, file_error};
use figlab_core::aggregate::bars::Arrangement;
use figlab_graph::{Color, Graph, Name, Operation, Trace, model::Mode};
use figlab_runner::bars::{Kind, Order, prepare};
use serde_json::Value;
use wasm_bindgen::prelude::*;

type Series = Vec<[f64; 2]>;

pub(super) struct Data {
    x: String,
    series: Vec<(String, Series)>,
    pub(super) arrangement: Arrangement,
}

impl Data {
    fn new(x: String, series: Vec<(String, Series)>, arrangement: Arrangement) -> Self {
        // Multiple trace IDs can refer to the same column. Keep one entry per
        // trace for visibility checks and find the rows by their absolute path.
        Self {
            x,
            series,
            arrangement,
        }
    }

    pub(super) fn partially_hidden(&self, count: usize) -> bool {
        count < self.series.len()
    }

    pub(super) fn visible(&self, paths: &[(&str, &str)]) -> Result<Vec<&[[f64; 2]]>, JsError> {
        if paths.len() > self.series.len() {
            return Err(JsError::new("Invalid bar selection"));
        }
        // Hidden traces form a subsequence of the stored drawing order.
        let mut remaining = self.series.iter();
        paths
            .iter()
            .map(|&(x, y)| {
                remaining
                    .find(|(key, _)| key == y)
                    .filter(|_| self.x == x)
                    .map(|(_, rows)| rows.as_slice())
                    .ok_or_else(|| JsError::new("E3001: missing bar series"))
            })
            .collect()
    }
}

/// Temporary columns that only replace the previous chart on success.
#[wasm_bindgen]
pub struct PreparedBars {
    data: Data,
    operations: Vec<String>,
}

#[wasm_bindgen]
impl PreparedBars {
    /// Take the createGraph and addTrace messages in drawing order.
    pub fn operations(&mut self) -> Vec<String> {
        std::mem::take(&mut self.operations)
    }
}

impl Samples {
    // The host already reserved command arrays, functions and any other
    // table being retained. Account for this table once, as in Quick Fit.
    fn bar_budget(&self, budget: Option<usize>) -> usize {
        budget
            .unwrap_or(IMPORT_LIMIT)
            .min(IMPORT_LIMIT)
            .saturating_sub(self.table_bytes.max(self.stored_bytes()))
    }
}

#[wasm_bindgen]
impl Samples {
    /// Discard the previous bar data only after all graph operations succeed.
    pub fn set_bars(&mut self, next: Option<PreparedBars>) {
        self.bars = next.map(|prepared| prepared.data);
        if self.bars.is_some() {
            *self.lines.get_mut() = Default::default();
        }
    }

    /// Stage the cache for a command graph before publishing the edit on the page.
    /// Read operations before set_bars. Changed category labels or bin widths
    /// give a replacement snapshot with the same IDs and hidden series.
    #[cfg(feature = "projects")]
    pub fn prepare_graph_bars(
        &self,
        graph: &str,
        budget: Option<usize>,
    ) -> Result<PreparedBars, JsError> {
        PreparedBars::from_graph(
            &self.project.store,
            serde_json::from_str(graph)?,
            self.bar_budget(budget),
        )
    }

    /// Prepare one histogram, a frequency table or bars for selected Y columns.
    pub fn prepare_bars(
        &self,
        selection: &str,
        budget: Option<usize>,
    ) -> Result<PreparedBars, JsError> {
        let request: Value = serde_json::from_str(selection)?;
        let bad = |message| file_error(&self.file, message);
        let x = request["x"]
            .as_str()
            .ok_or_else(|| bad("missing bar column"))?;
        let kind = request["bars"]
            .as_str()
            .ok_or_else(|| bad("missing bar type"))?;
        let mut names: Vec<String> = serde_json::from_value(request["y"].clone())?;
        let kind = match kind {
            "histogram" => Kind::Histogram(
                request["bins"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| bad("use 1 to 100000 histogram bins"))?,
            ),
            "count" => Kind::Count,
            "group" => Kind::Group,
            "stack" => Kind::Stack,
            _ => return Err(bad("expected grouped or stacked bars")),
        };
        let labels;
        let order = match &request["order"] {
            _ if matches!(kind, Kind::Histogram(_)) => Order::Data,
            Value::Null => Order::Data,
            Value::String(name) if name == "data" => Order::Data,
            Value::String(name) if name == "name" => Order::Name,
            Value::String(name) if name == "value" => Order::Value,
            Value::Array(_) => {
                labels = serde_json::from_value::<Vec<String>>(request["order"].clone())
                    .map_err(|_| bad("list each category once"))?;
                Order::Custom(&labels)
            }
            _ => return Err(bad("list each category once")),
        };
        let columns = names.iter().map(String::as_str).collect::<Vec<_>>();
        let prepared = prepare(
            &self.project.store,
            kind,
            x,
            &columns,
            order,
            self.bar_budget(budget),
        )
        .map_err(|e| bad(e.message))?;
        let arrangement = prepared.arrangement();
        let values = prepared.series;
        let bars = prepared.settings;
        let counts = kind.counts();
        let mut graph = Graph::new(self.graph_id(), "60mm", "45mm")?;
        graph.axes.bars = Some(bars);
        if counts {
            graph.axes.left.label = "count".into();
            names = vec![x.into()];
        } else if names.len() > 1 {
            graph.axes.left.label = "value".into();
        }
        let mut operations = vec![serde_json::to_string(&Operation::CreateGraph {
            graph,
            replace: false,
        })?];
        let x = self
            .project
            .store
            .resolve(x)
            .map_err(super::name_error)?
            .to_owned();
        let mut series = Vec::with_capacity(names.len());
        for (i, (name, points)) in names.iter().zip(values).enumerate() {
            let y = self
                .project
                .store
                .resolve(name)
                .map_err(super::name_error)?
                .to_owned();
            // During restore the graph already owns the IDs. Only its
            // cache is needed and a column can be an absolute path.
            if request["restore"].as_bool() == Some(true) {
                series.push((y, points));
                continue;
            }
            let mut trace = Trace::line(if counts { "count" } else { name }, &x, &y)?;
            trace.style.mode = Mode::Bars;
            trace.style.color = Color::quick_plot(i);
            operations.push(serde_json::to_string(&Operation::AddTrace {
                graph: Name::new(self.graph_id())?,
                trace,
                replace: false,
            })?);
            series.push((y, points));
        }
        Ok(PreparedBars {
            data: Data::new(x, series, arrangement),
            operations,
        })
    }
}

#[cfg(feature = "projects")]
impl PreparedBars {
    pub(super) fn from_graph(
        store: &super::Store,
        mut graph: Graph,
        budget: usize,
    ) -> Result<Self, JsError> {
        let prepared = figlab_runner::bars::for_graph(store, &graph, budget)
            .map_err(|error| JsError::new(&format!("{}: {}", error.code, error.message)))?;
        let arrangement = prepared.arrangement();
        let x = graph
            .traces()
            .first()
            .map_or("", |trace| trace.x.as_str())
            .to_owned();
        let series = graph
            .traces()
            .iter()
            .zip(prepared.series)
            .map(|(t, rows)| (t.y.as_str().to_owned(), rows))
            .collect();
        let mut operations = Vec::new();
        if graph.axes.bars.as_ref() != Some(&prepared.settings) {
            graph.axes.bars = Some(prepared.settings);
            operations.push(serde_json::to_string(&Operation::CreateGraph {
                graph,
                replace: true,
            })?);
        }
        Ok(PreparedBars {
            data: Data::new(x, series, arrangement),
            operations,
        })
    }
}
