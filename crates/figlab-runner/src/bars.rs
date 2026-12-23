//! Build bar series from the original columns for Quick Plot and commands.
//! Keep only the paths and settings in the graph. Recompute on export.

use figlab_core::{
    aggregate::{AggregateError, bars::Arrangement, histogram},
    data::Samples,
    line::LogAxes,
    shaped::Shape,
    store::Store,
};
use figlab_graph::{Graph, model::Bars};
use std::collections::BTreeMap;

mod command;
pub(super) use command::{Plot, set_order};

// Bars cross to the page without decimation. Use the same limits on native.
const MAX_BARS: usize = 100_000;
const MAX_LABEL_BYTES: usize = 256 * 1024;

/// How a selection supplies its bar values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One slot per series per row.
    Group,
    /// Separate stacks for positive and negative values.
    Stack,
    /// Count the rows with each label.
    Count,
    /// Count finite values in this many equal bins.
    Histogram(u32),
}

impl Kind {
    fn from_settings(settings: &Bars) -> Self {
        match settings {
            Bars::Group { .. } => Self::Group,
            Bars::Stack { .. } => Self::Stack,
            Bars::Count { .. } => Self::Count,
            Bars::Histogram { bins, .. } => Self::Histogram(*bins),
        }
    }

    /// Both trace paths refer to the original input for these modes.
    pub fn counts(self) -> bool {
        matches!(self, Self::Count | Self::Histogram(_))
    }
}

/// Tick order for a category chart.
#[derive(Clone, Copy)]
pub enum Order<'a> {
    /// First appearance in the data.
    Data,
    /// Ascending text order.
    Name,
    /// Descending count or largest finite first-series value.
    Value,
    /// A new request must name every category exactly once.
    Custom(&'a [String]),
    /// After data edits keep surviving ticks and append new ones in data order.
    Saved(&'a [String]),
}

/// Computed settings and points in trace order.
pub struct Prepared {
    /// Refreshed labels or bin width.
    pub settings: Bars,
    /// A count or histogram has one series.
    pub series: Vec<Vec<[f64; 2]>>,
}

impl Prepared {
    /// Use the same bar geometry for drawing and hit testing.
    pub fn arrangement(&self) -> Arrangement {
        match self.settings {
            Bars::Histogram { width, .. } => Arrangement::Histogram { width },
            Bars::Stack { .. } => Arrangement::Stack,
            _ => Arrangement::Group,
        }
    }
}

/// A failed preparation leaves the previous figure intact.
#[derive(Debug)]
pub struct Error {
    /// Command diagnostic identifier.
    pub code: &'static str,
    /// Explanation for the CLI and browser.
    pub message: &'static str,
}

impl Error {
    fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }

    fn invalid(message: &'static str) -> Self {
        Self::new("E4005", message)
    }

    fn limit(message: &'static str) -> Self {
        Self::new("E5007", message)
    }
}

// Charge working storage in the same units on native and wasm.
fn charge(remaining: &mut usize, bytes: usize) -> Result<(), Error> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or_else(|| Error::limit("bars exceed the memory budget"))?;
    Ok(())
}

/// Compute a selection from resolved paths. Counts and histograms use X only.
/// Pass the working space left after the live store and procedures.
pub fn prepare(
    store: &Store,
    kind: Kind,
    x: &str,
    ys: &[&str],
    order: Order<'_>,
    mut remaining: usize,
) -> Result<Prepared, Error> {
    let data = if let Kind::Histogram(bins) = kind {
        if !(1..=MAX_BARS as u32).contains(&bins) {
            return Err(Error::invalid("use 1 to 100000 histogram bins"));
        }
        let source = store
            .array(x)
            .map_err(|_| Error::new("E4004", "expected a numeric histogram column"))?;
        // Each bin needs a boundary, a count and an xy pair.
        charge(&mut remaining, bins as usize * 32)?;
        charge(&mut remaining, source.array.data_unit.len())?;
        let counts = histogram(&source.array, bins as usize).map_err(|e| match e {
            AggregateError::TooLarge => Error::limit("histogram exceeds the memory budget"),
            _ => Error::invalid("cannot represent these histogram bins"),
        })?;
        let width = counts.coordinates().unwrap().step;
        let points = counts
            .values()
            .iter()
            .enumerate()
            .map(|(i, &n)| [counts.coordinate_at(i).unwrap(), n])
            .collect();
        Prepared {
            settings: Bars::Histogram { bins, width },
            series: vec![points],
        }
    } else {
        categories(store, kind, x, ys, order, remaining)?
    };
    data.arrangement()
        .visit(
            &data.series.iter().map(Vec::as_slice).collect::<Vec<_>>(),
            LogAxes::default(),
            |_| {},
        )
        .ok_or_else(|| Error::invalid("cannot represent the bar range"))?;
    Ok(data)
}

fn category_column<'a>(store: &'a Store, x: &str) -> Result<&'a [Option<String>], Error> {
    let wrong_x = || Error::new("E4004", "expected a string category column");
    let input = store.data(x).map_err(|_| wrong_x())?;
    let (Shape::Vector(_), Samples::Text(text)) = (input.shape(), input.samples()) else {
        return Err(wrong_x());
    };
    Ok(text)
}

fn categories(
    store: &Store,
    kind: Kind,
    x: &str,
    names: &[&str],
    order: Order<'_>,
    mut remaining: usize,
) -> Result<Prepared, Error> {
    let text = category_column(store, x)?;
    if kind != Kind::Count {
        if names.is_empty() {
            return Err(Error::invalid("expected grouped or stacked bars"));
        }
        let bars = text.iter().flatten().count().saturating_mul(names.len());
        if bars > MAX_BARS {
            return Err(Error::limit(
                "more than 100000 bars. Choose category counts instead",
            ));
        }
        // Allow row indices, plotted pairs and series buffers.
        charge(&mut remaining, bars * 32)?;
        charge(&mut remaining, names.len().saturating_mul(96))?;
    }

    // Borrow the original strings. Stop before allocating a new entry when
    // either chart limit is reached, even for a very large text column.
    let mut by_label = BTreeMap::<&str, usize>::new();
    let mut labels = Vec::new();
    let mut counts = Vec::<usize>::new();
    let mut bytes = 0usize;
    for name in text.iter().flatten() {
        if let Some(&index) = by_label.get(name.as_str()) {
            counts[index] += 1;
            continue;
        }
        bytes = bytes.saturating_add(name.len());
        if labels.len() == MAX_BARS || bytes > MAX_LABEL_BYTES {
            return Err(Error::limit("too many category labels to draw"));
        }
        // Budget for the index, row buckets, sorting, counts and points.
        // The final graph and its staged snapshot own the label text.
        charge(&mut remaining, 384 + name.len() * 2)?;
        by_label.insert(name, labels.len());
        labels.push(name.as_str());
        counts.push(1);
    }
    if labels.is_empty() {
        return Err(Error::invalid("no categories to draw"));
    }
    if labels.iter().flat_map(|s| s.chars()).any(|c| {
        matches!(c,
            '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'
        )
    }) {
        return Err(Error::invalid("invalid XML character in category name"));
    }
    let mut order_ids = (0..labels.len()).collect::<Vec<_>>();
    let mut rows = Vec::new();
    let mut columns = Vec::new();
    let mut scores: Vec<_> = counts.iter().map(|&n| n as f64).collect();
    if kind != Kind::Count {
        for name in names {
            let series = store
                .array(name)
                .map_err(|_| Error::new("E4004", "expected a numeric bar column"))?;
            if series.array.values().len() != text.len() {
                return Err(Error::new(
                    "E5003",
                    "category and bar columns must have the same length",
                ));
            }
            columns.push(series.array);
        }
        // Group by category in one pass. Each bucket preserves input order.
        rows = counts.iter().map(|&n| Vec::with_capacity(n)).collect();
        scores.fill(f64::NEG_INFINITY);
        for (row, label) in text.iter().enumerate() {
            let Some(label) = label else { continue };
            let index = by_label[label.as_str()];
            let y = columns[0].values()[row];
            if y.is_finite() {
                scores[index] = scores[index].max(y);
            }
            rows[index].push(row);
        }
    }

    match order {
        Order::Data => (),
        Order::Name => order_ids = by_label.values().copied().collect(),
        Order::Value => order_ids.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap()),
        Order::Custom(list) | Order::Saved(list) => {
            let saved = matches!(order, Order::Saved(_));
            order_ids.clear();
            let mut seen = vec![false; labels.len()];
            for name in list {
                let Some(&id) = by_label.get(name.as_str()) else {
                    if saved {
                        continue;
                    }
                    return Err(Error::invalid("unknown category in order"));
                };
                if std::mem::replace(&mut seen[id], true) {
                    return Err(Error::invalid("repeated category in order"));
                }
                order_ids.push(id);
            }
            if saved {
                order_ids.extend((0..labels.len()).filter(|&i| !seen[i]));
            } else if order_ids.len() != labels.len() {
                return Err(Error::invalid("list each category once"));
            }
        }
    }
    let labels = order_ids.iter().map(|&i| labels[i].to_owned()).collect();
    if kind == Kind::Count {
        let values = order_ids
            .iter()
            .enumerate()
            .map(|(i, &id)| [i as f64, counts[id] as f64])
            .collect();
        return Ok(Prepared {
            settings: Bars::Count { labels },
            series: vec![values],
        });
    }
    let mut values = Vec::with_capacity(columns.len());
    for array in columns {
        let mut points = Vec::new();
        for (position, &index) in order_ids.iter().enumerate() {
            for &row in &rows[index] {
                points.push([position as f64, array.values()[row]]);
            }
        }
        values.push(points);
    }
    let bars = if kind == Kind::Group {
        Bars::Group { labels }
    } else {
        Bars::Stack { labels }
    };
    Ok(Prepared {
        settings: bars,
        series: values,
    })
}

impl Prepared {
    /// Select rows for the stored view without losing hidden series from the cache.
    pub fn visible(&self, graph: &Graph) -> Vec<&[[f64; 2]]> {
        graph
            .traces()
            .iter()
            .zip(&self.series)
            .filter(|(t, _)| t.visible)
            .map(|(_, data)| data.as_slice())
            .collect()
    }
}

/// Rebuild all series from absolute paths, including any hidden traces.
/// Supply the refreshed settings to layout along with the visible series.
/// The working budget excludes the store and active procedures.
pub fn for_graph(store: &Store, graph: &Graph, budget: usize) -> Result<Prepared, Error> {
    let bars = graph
        .axes
        .bars
        .as_ref()
        .ok_or_else(|| Error::invalid("expected a bar graph"))?;
    let order = bars.labels().map_or(Order::Data, Order::Saved);
    ordered_graph(store, graph, bars, order, budget)
}

fn ordered_graph(
    store: &Store,
    graph: &Graph,
    bars: &Bars,
    order: Order<'_>,
    budget: usize,
) -> Result<Prepared, Error> {
    let Some(first) = graph.traces().first() else {
        return Ok(Prepared {
            settings: bars.clone(),
            series: Vec::new(),
        });
    };
    let kind = Kind::from_settings(bars);
    if graph.traces().iter().any(|trace| trace.x != first.x) {
        return Err(Error::invalid("bar traces must share one X column"));
    }
    if kind.counts() && (graph.traces().len() != 1 || first.x != first.y) {
        return Err(Error::invalid(
            "counts and histograms require a single input column",
        ));
    }
    let ys = graph
        .traces()
        .iter()
        .map(|t| t.y.as_str())
        .collect::<Vec<_>>();
    prepare(store, kind, first.x.as_str(), &ys, order, budget)
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_core::{array::NumericArray, data::Array, store::OnConflict};

    fn with_labels(labels: Vec<Option<String>>) -> Store {
        let mut store = Store::default();
        let text = Array::new(Shape::Vector(labels.len()), Samples::Text(labels)).unwrap();
        store
            .insert_array("labels", text, OnConflict::Reject)
            .unwrap();
        store
    }

    #[test]
    fn only_distinct_text_uses_the_label_budget() {
        let label = "x".repeat(MAX_LABEL_BYTES);
        let store = with_labels(vec![Some(label.clone()), None, Some(label)]);
        let counts = prepare(
            &store,
            Kind::Count,
            "labels",
            &[],
            Order::Data,
            crate::LIMIT,
        )
        .unwrap();
        assert_eq!(counts.series[0], [[0., 2.]]);
        // This new label exceeds the distinct byte limit. Reject it before
        // charging another category to the small working budget.
        let store = with_labels(vec![Some("x".repeat(MAX_LABEL_BYTES)), Some("a".into())]);
        let result = prepare(
            &store,
            Kind::Count,
            "labels",
            &[],
            Order::Data,
            384 + 2 * MAX_LABEL_BYTES,
        );
        let error = result.err().unwrap();
        assert_eq!(error.code, "E5007");
        assert_eq!(error.message, "too many category labels to draw");
    }

    #[test]
    fn the_budget_includes_other_live_columns_before_counting_or_binning() {
        let mut store = with_labels(vec![Some("a".into()), Some("b".into())]);
        store
            .insert_array("y", NumericArray::new(vec![1., 2.]), OnConflict::Reject)
            .unwrap();
        let mut session = crate::Session::default();
        *session.store_mut() = store;
        let mut source = vec![b' '; 3_905_000];
        source[..2].copy_from_slice(b"//");
        session
            .replace_functions([("large.figf".to_owned(), source)].into())
            .unwrap();
        for occupied in [false, true] {
            if occupied {
                let remainder = session.procedure_budget();
                assert!(remainder < 636_000);
                session
                    .store_mut()
                    .insert_variable(
                        "other",
                        figlab_core::store::Variable::Text("x".repeat(remainder)),
                        OnConflict::Reject,
                    )
                    .unwrap();
            }
            for (kind, x) in [
                (Kind::Count, "labels"),
                (Kind::Group, "labels"),
                (Kind::Stack, "labels"),
                (Kind::Histogram(2), "y"),
            ] {
                let values = if kind.counts() { &[][..] } else { &["y"][..] };
                let result = prepare(
                    session.store(),
                    kind,
                    x,
                    values,
                    Order::Data,
                    session.procedure_budget(),
                );
                if occupied {
                    assert_eq!(result.err().unwrap().code, "E5007", "{kind:?}");
                } else {
                    assert!(result.is_ok(), "{kind:?}");
                }
            }
        }
    }
}
