//! Validate the next plot using a private graph snapshot. Publish the settings
//! and the new trace together only after every column and bar has been checked.

use super::{Kind, MAX_BARS, MAX_LABEL_BYTES, Order, ordered_graph, prepare};
use crate::{Host, LIMIT, RunError, eval, functions::Functions, prepare::Column, target_graph};
use figlab_core::{data::Samples, shaped::Shape, store::Store};
use figlab_graph::{
    AxisRange, Color, Graph, GraphError, Operation, Scale, Trace,
    model::{Bars, Mode},
};
use figlab_lang::{
    lexer::{Position, Token},
    parser::{ExprId, ExprKind, Parsed},
};

pub(crate) struct Plot<'a> {
    pub kind: Kind,
    pub input: Column<'a>,
    pub values: Option<Column<'a>>,
    pub trace: (String, Position),
    pub color: Color,
    pub replace: bool,
    pub style_at: Position,
    pub mode_at: Position,
}

fn resolve<'a>(store: &'a Store, column: &Column<'_>) -> Result<&'a str, RunError> {
    store
        .resolve(&column.path)
        .map_err(|_| eval::missing(store, column.parts, false))
}

impl Plot<'_> {
    pub(crate) async fn run(
        self,
        host: &mut impl Host,
        store: &Store,
        graph: Token<'_>,
        budget: usize,
    ) -> Result<(), RunError> {
        let x_at = self.input.parts[0].start;
        let y = if let Some(column) = &self.values {
            let path = resolve(store, column)?;
            let values = store.array(path).map_err(|e| {
                RunError::new(
                    e.code(),
                    column.parts[0].start,
                    "expected a numeric bar column",
                )
            })?;
            Some((path, values.array.len()))
        } else {
            None
        };
        let x = resolve(store, &self.input)?;
        // Check Y, X and their lengths before asking the host for the graph.
        if let Kind::Histogram(_) = self.kind {
            store
                .array(x)
                .map_err(|_| RunError::new("E4004", x_at, "expected a numeric histogram column"))?;
        } else {
            let labels = super::category_column(store, x)
                .map_err(|e| RunError::new(e.code, x_at, e.message))?;
            if let Some((_, len)) = y
                && len != labels.len()
            {
                return Err(RunError::new(
                    "E5003",
                    x_at,
                    "category and bar columns must have the same length",
                ));
            }
        }
        let y = y.map(|(path, _)| path);
        let (name, at) = self.trace;
        let mut trace =
            Trace::line(&name, x, y.unwrap_or(x)).map_err(|e| RunError::graph(at, e))?;
        trace.style.mode = Mode::Bars;
        trace.style.color = self.color;
        let mut next = target_graph(host, graph).await?;
        let incompatible = |message| RunError::new("E4005", self.mode_at, message);
        match &next.axes.bars {
            None if !next.traces().is_empty() || next.axes.x_time_origin.is_some() => {
                return Err(RunError::new(
                    "E4005",
                    self.style_at,
                    "cannot mix bars and lines",
                ));
            }
            Some(settings)
                if !matches!(
                    (self.kind, settings),
                    (Kind::Group, Bars::Group { .. })
                        | (Kind::Stack, Bars::Stack { .. })
                        | (Kind::Count, Bars::Count { .. })
                        | (Kind::Histogram(_), Bars::Histogram { .. })
                ) =>
            {
                return Err(incompatible("cannot mix bar modes"));
            }
            _ => {}
        }
        let traces = next.traces();
        let replacing = traces.iter().position(|t| t.id == trace.id);
        if replacing.is_some() && !self.replace {
            return Err(RunError::graph(at, GraphError::Exists(trace.id)));
        }
        if self.kind.counts() && !traces.is_empty() && replacing.is_none() {
            return Err(incompatible(
                "counts and histograms require a single input column",
            ));
        }
        if traces
            .iter()
            .enumerate()
            .any(|(i, t)| Some(i) != replacing && t.x != trace.x)
        {
            return Err(RunError::new(
                "E4005",
                x_at,
                "bar traces must share one X column",
            ));
        }
        if !matches!(self.kind, Kind::Histogram(_))
            && (next.axes.bottom.scale == Scale::Log
                || matches!(next.axes.bottom.range, AxisRange::Fixed(_)))
        {
            return Err(RunError::new(
                "E5010",
                x_at,
                "a category axis needs linear scale and automatic ranges",
            ));
        }
        let mut ys = traces.iter().map(|t| t.y.as_str()).collect::<Vec<_>>();
        if let Some(y) = y {
            match replacing {
                Some(i) => ys[i] = y,
                None => ys.push(y),
            }
        }
        let order = next
            .axes
            .bars
            .as_ref()
            .and_then(Bars::labels)
            .map_or(Order::Data, Order::Saved);
        let data = prepare(store, self.kind, x, &ys, order, budget)
            .map_err(|e| RunError::new(e.code, x_at, e.message))?;
        next.axes.bars = Some(data.settings);
        if self.kind.counts() && next.axes.left.label.is_empty() {
            next.axes.left.label = "count".into();
        }
        let next = next
            .with_trace(trace, self.replace)
            .map_err(|e| RunError::graph(at, e))?;
        host.apply(Operation::CreateGraph {
            graph: next,
            replace: true,
        })
        .await
        .map_err(|e| RunError::graph(graph.start, e))
    }
}

pub(crate) fn set_order(
    graph: &mut Graph,
    store: &Store,
    file: &Parsed<'_>,
    functions: &Functions<'_>,
    id: ExprId,
) -> Result<(), RunError> {
    let at = file[id].start;
    let invalid = || RunError::new("E4005", at, "order requires categories on the bottom axis");
    let bars = graph
        .axes
        .bars
        .as_ref()
        .filter(|b| b.labels().is_some())
        .ok_or_else(invalid)?;
    if graph.traces().is_empty() {
        return Err(invalid());
    }
    let budget = LIMIT
        .saturating_sub(store.value_bytes())
        .saturating_sub(functions.bytes);
    let mut labels = Vec::new();
    let mut bytes = 0usize;
    let mut add = |label: String| {
        bytes = bytes.saturating_add(label.len());
        if bytes > MAX_LABEL_BYTES || labels.len() >= MAX_BARS {
            return Err(RunError::new(
                "E5007",
                at,
                "too many category labels to draw",
            ));
        }
        labels.push(label);
        Ok(())
    };
    let order = match &file[id].kind {
        ExprKind::Ref(path) if path.len() == 1 => match path[0].text {
            "data" => Order::Data,
            "name" => Order::Name,
            "value" => Order::Value,
            _ => return Err(invalid()),
        },
        ExprKind::List(items) => {
            for &item in items {
                let eval::Value::Text(text) = eval::evaluate(store, functions, file, item, budget)?
                else {
                    return Err(RunError::new(
                        "E4004",
                        file[item].start,
                        "expected a category name",
                    ));
                };
                add(text)?;
            }
            Order::Custom(&labels)
        }
        _ => {
            let wrong_type = || RunError::new("E4004", at, "expected a list of category names");
            let eval::Value::Array(array) = eval::evaluate(store, functions, file, id, budget)?
            else {
                return Err(wrong_type());
            };
            let (Shape::Vector(_), Samples::Text(names)) = (array.shape(), array.samples()) else {
                return Err(wrong_type());
            };
            for name in names {
                let name = name.as_ref().ok_or_else(|| {
                    RunError::new("E4005", at, "a category name cannot be missing")
                })?;
                add(name.clone())?;
            }
            Order::Custom(&labels)
        }
    };
    let remaining = budget
        .saturating_sub(bytes)
        .saturating_sub(labels.len() * 24);
    let prepared = ordered_graph(store, graph, bars, order, remaining)
        .map_err(|e| RunError::new(e.code, at, e.message))?;
    graph.axes.bars = Some(prepared.settings);
    Ok(())
}
