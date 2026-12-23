//! Derive a small table of bars in the worker. Keep the original columns
//! untouched, including the row order and any missing values.

use super::{Samples, file_error};
use figlab_core::{
    aggregate::{bars::Arrangement, count, histogram},
    line::LogAxes,
};
use figlab_graph::{
    Color, Graph, Name, Operation, Trace,
    model::{Bars, Mode},
};
use serde_json::Value;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

// Bars and ticks cross to the page without line decimation. Keep the
// transfer and the resulting draw data small even on a very large file.
const MAX_BARS: usize = 100_000;
const MAX_LABEL_BYTES: usize = 256 * 1024;

type Series = Vec<[f64; 2]>;

pub(super) struct Data {
    x: String,
    series: BTreeMap<String, Series>,
    pub(super) arrangement: Arrangement,
}

impl Data {
    pub(super) fn partially_hidden(&self, count: usize) -> bool {
        count < self.series.len()
    }

    pub(super) fn visible(&self, paths: &[(&str, &str)]) -> Result<Vec<&[[f64; 2]]>, JsError> {
        if paths.len() > self.series.len() {
            return Err(JsError::new("Invalid bar selection"));
        }
        paths
            .iter()
            .map(|&(x, y)| {
                self.series
                    .get(y)
                    .filter(|_| self.x == x)
                    .map(Vec::as_slice)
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

#[wasm_bindgen]
impl Samples {
    /// Discard the previous bar data only after all graph operations succeed.
    pub fn set_bars(&mut self, next: Option<PreparedBars>) {
        self.bars = next.map(|prepared| prepared.data);
        if self.bars.is_some() {
            *self.lines.get_mut() = Default::default();
        }
    }

    /// Prepare one histogram, a frequency table or bars for selected Y columns.
    pub fn prepare_bars(&self, selection: &str) -> Result<PreparedBars, JsError> {
        let request: Value = serde_json::from_str(selection)?;
        let bad = |message| file_error(&self.file, message);
        let x = request["x"]
            .as_str()
            .ok_or_else(|| bad("missing bar column"))?;
        let kind = request["bars"]
            .as_str()
            .ok_or_else(|| bad("missing bar type"))?;
        let mut names: Vec<String> = serde_json::from_value(request["y"].clone())?;
        let (bars, values) = if kind == "histogram" {
            let bins = request["bins"]
                .as_u64()
                .filter(|n| (1..=MAX_BARS as u64).contains(n))
                .ok_or_else(|| bad("use 1 to 100000 histogram bins"))?
                as usize;
            let source = self
                .project
                .store
                .array(x)
                .map_err(|_| bad("expected a numeric histogram column"))?;
            let counts = histogram(&source.array, bins)
                .map_err(|_| bad("cannot represent these histogram bins"))?;
            let width = counts.coordinates().unwrap().step;
            let points = counts
                .values()
                .iter()
                .enumerate()
                .map(|(i, &n)| [counts.coordinate_at(i).unwrap(), n])
                .collect();
            (
                Bars::Histogram {
                    bins: bins as u32,
                    width,
                },
                vec![points],
            )
        } else {
            self.categories(kind, x, &names, &request["order"])
                .map_err(bad)?
        };
        let arrangement = match &bars {
            Bars::Histogram { width, .. } => Arrangement::Histogram { width: *width },
            Bars::Stack { .. } => Arrangement::Stack,
            _ => Arrangement::Group,
        };
        arrangement
            .visit(
                &values.iter().map(Vec::as_slice).collect::<Vec<_>>(),
                LogAxes::default(),
                |_| {},
            )
            .ok_or_else(|| bad("cannot represent the bar range"))?;
        let counts = matches!(bars, Bars::Count { .. } | Bars::Histogram { .. });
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
        let mut series = BTreeMap::new();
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
                series.insert(y, points);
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
            series.insert(y, points);
        }
        Ok(PreparedBars {
            data: Data {
                x,
                series,
                arrangement,
            },
            operations,
        })
    }
}

impl Samples {
    fn categories(
        &self,
        kind: &str,
        x: &str,
        names: &[String],
        order: &Value,
    ) -> Result<(Bars, Vec<Series>), &'static str> {
        let text = self
            .text_column(x)
            .ok_or("expected a string category column")?;
        let counts = count(text).map_err(|_| "category counts exceed the memory budget")?;
        let labels = counts.dimension_labels.as_ref().unwrap();
        if labels.is_empty() {
            return Err("no categories to draw");
        }
        if labels.len() > MAX_BARS
            || labels.iter().map(String::len).sum::<usize>() > MAX_LABEL_BYTES
        {
            return Err("too many category labels to draw");
        }
        if labels.iter().flat_map(|s| s.chars()).any(|c| {
            matches!(c,
                '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'
            )
        }) {
            return Err("invalid XML character in category name");
        }
        let mut order_ids = (0..labels.len()).collect::<Vec<_>>();
        let by_label = labels
            .iter()
            .enumerate()
            .map(|(i, s)| (s.as_str(), i))
            .collect::<BTreeMap<_, _>>();
        let mut rows = Vec::new();
        let mut columns = Vec::new();
        let mut scores = counts.values().to_vec();
        if kind != "count" {
            if names.is_empty() || !matches!(kind, "group" | "stack") {
                return Err("expected grouped or stacked bars");
            }
            if text.iter().flatten().count().saturating_mul(names.len()) > MAX_BARS {
                return Err("more than 100000 bars. Choose category counts instead");
            }
            for name in names {
                let series = self
                    .project
                    .store
                    .array(name)
                    .map_err(|_| "expected a numeric bar column")?;
                if series.array.values().len() != text.len() {
                    return Err("category and bar columns must have the same length");
                }
                columns.push(series.array);
            }
            scores.fill(f64::NEG_INFINITY);
            for (row, label) in text.iter().enumerate() {
                let Some(label) = label else { continue };
                let index = by_label[label.as_str()];
                let y = columns[0].values()[row];
                if y.is_finite() {
                    scores[index] = scores[index].max(y);
                }
                rows.push((index, row));
            }
        }
        match order {
            Value::Null => (),
            Value::String(s) if s == "data" => (),
            Value::String(s) if s == "name" => order_ids.sort_by_key(|&i| &labels[i]),
            Value::String(s) if s == "value" => {
                order_ids.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap())
            }
            Value::Array(list) if list.len() == labels.len() => {
                let mut seen = vec![false; labels.len()];
                for (id, name) in order_ids.iter_mut().zip(list) {
                    *id = *name
                        .as_str()
                        .and_then(|key| by_label.get(key))
                        .ok_or("unknown category in order")?;
                    if std::mem::replace(&mut seen[*id], true) {
                        return Err("repeated category in order");
                    }
                }
            }
            _ => return Err("list each category once"),
        }
        let labels = order_ids.iter().map(|&i| labels[i].clone()).collect();
        if kind == "count" {
            let values = order_ids
                .iter()
                .enumerate()
                .map(|(i, &id)| [i as f64, counts.values()[id]])
                .collect();
            return Ok((Bars::Count { labels }, vec![values]));
        }
        let mut position = vec![0; order_ids.len()];
        for (i, id) in order_ids.into_iter().enumerate() {
            position[id] = i;
        }
        rows.sort_by_key(|&(id, _)| position[id]);
        let values = columns
            .into_iter()
            .map(|array| {
                rows.iter()
                    .map(|&(id, row)| [position[id] as f64, array.values()[row]])
                    .collect()
            })
            .collect();
        let bars = if kind == "group" {
            Bars::Group { labels }
        } else {
            Bars::Stack { labels }
        };
        Ok((bars, values))
    }
}
