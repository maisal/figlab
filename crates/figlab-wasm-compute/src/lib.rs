//! Browser entry point for the compute worker (spec.md Section 4).

mod bars;
#[cfg(feature = "projects")]
mod commands;
mod fit;
mod functions;
mod imports;
#[cfg(feature = "projects")]
mod overlay;
mod overrides;
#[cfg(feature = "projects")]
mod project;
#[cfg(any(feature = "projects", test))]
mod table_read;
#[cfg(feature = "projects")]
mod table_write;
#[cfg(feature = "projects")]
mod undo;

use wasm_bindgen::prelude::*;

use figlab_core::{
    data::Samples as Buffer,
    line::{HoverQuery, LineError, LineTrace, LogAxes, Resolution},
    store::{OnConflict, Store},
};
use figlab_graph::{Color, Graph, Name, Operation, Trace};
use figlab_io::{
    FileMetadata, ImportError, column_names,
    detect::{ColumnData, NumericStream, Overrides, Table, detect_with_budget},
    load,
};
use figlab_runner::{
    error_summary,
    points::{LineCache, SelectionError, export_resolution},
};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Identify the loaded module when checking a production build.
#[wasm_bindgen]
pub fn package_name() -> String {
    env!("CARGO_PKG_NAME").to_owned()
}

const GRAPH: &str = "fig1";
const IMPORT_LIMIT: usize = 2_000_000_000;

fn file_error(file: &str, reason: impl std::fmt::Display) -> JsError {
    JsError::new(&format!("E5007: cannot read or write '{file}': {reason}"))
}

/// Storage for slices of one dropped file. JavaScript copies each slice
/// directly into this allocation in the compute worker.
#[wasm_bindgen]
pub struct CsvInput(Vec<u8>, usize);

#[wasm_bindgen]
impl CsvInput {
    /// Reserve one contiguous input for table detection.
    #[wasm_bindgen(constructor)]
    pub fn new(size: usize, budget: Option<usize>) -> Result<Self, JsError> {
        let budget = budget.unwrap_or(IMPORT_LIMIT).min(IMPORT_LIMIT);
        if size > budget {
            return Err(JsError::new("the file exceeds the import memory budget"));
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| JsError::new("the file is too large"))?;
        bytes.resize(size, 0);
        Ok(Self(bytes, budget))
    }

    /// Byte offset of the input in compute memory.
    pub fn address(&self) -> usize {
        self.0.as_ptr() as usize
    }

    /// Consume the file, keeping the arrays only in this worker.
    pub fn finish(self, file: &str, modified_ms: i64) -> Result<Samples, JsError> {
        self.import(file, modified_ms, Overrides::default())
    }

    /// Re-read a file with optional text-table settings from the import panel.
    pub fn finish_with(
        self,
        file: &str,
        modified_ms: i64,
        options_json: &str,
    ) -> Result<Samples, JsError> {
        let options = overrides::parse(options_json).map_err(|reason| file_error(file, reason))?;
        self.import(file, modified_ms, options)
    }
}

impl CsvInput {
    fn import(self, file: &str, modified_ms: i64, options: Overrides) -> Result<Samples, JsError> {
        let budget = self.1;
        let table =
            detect_with_budget(&self.0, file, &options, budget).map_err(|err| match err {
                ImportError::File { reason, .. } => file_error(file, reason),
                ImportError::Name(e) => name_error(e),
            })?;
        let input_size = self.0.len();
        drop(self);
        Samples::from_table(table, input_size, file, modified_ms, options, budget)
    }
}

/// An incremental numeric CSV import. Free it to discard uncommitted rows.
#[wasm_bindgen]
pub struct CsvStream {
    reader: NumericStream,
    size: usize,
    budget: usize,
}

#[wasm_bindgen]
impl CsvStream {
    /// Start a file. The general reader handles other table formats.
    #[wasm_bindgen(constructor)]
    pub fn new(size: usize, budget: Option<usize>) -> Self {
        let budget = budget.unwrap_or(IMPORT_LIMIT).min(IMPORT_LIMIT);
        Self {
            reader: NumericStream::with_budget(size, budget),
            size,
            budget,
        }
    }

    /// False means the caller must reopen this file with the general reader.
    pub fn push(&mut self, bytes: &[u8]) -> bool {
        self.reader.push(bytes)
    }

    /// Consume the reader. An incomplete or ambiguous table requests a fallback.
    pub fn finish(self, file: &str, modified_ms: i64) -> Result<Option<Samples>, JsError> {
        self.reader
            .finish()
            .map(|table| {
                Samples::from_table(
                    table,
                    self.size,
                    file,
                    modified_ms,
                    Overrides::default(),
                    self.budget,
                )
            })
            .transpose()
    }
}

impl Samples {
    fn from_table(
        table: Table,
        input_size: usize,
        file: &str,
        modified_ms: i64,
        options: Overrides,
        budget: usize,
    ) -> Result<Self, JsError> {
        let repeated = file.len().saturating_add(overrides::note_size(&options));
        let table_bytes = table_cost(&table, input_size, repeated);
        if table_bytes > budget {
            return Err(file_error(
                file,
                "column summaries exceed the memory budget",
            ));
        };
        let preamble: Arc<[String]> = table.metadata.into();
        let settings = load::settings(&table.settings, &options);
        let names = if let Some(names) = options.names {
            names
        } else {
            // Quick Plot treats later copies of a label like missing names.
            // Keep the source labels for display and notes. The shared name
            // allocator still reserves later names and checks ASCII case.
            let mut seen = BTreeSet::new();
            let labels = table
                .columns
                .iter()
                .map(|c| c.label.as_deref().filter(|label| seen.insert(*label)))
                .collect::<Vec<_>>();
            column_names(&labels).map_err(name_error)?
        };
        let mut store = Store::default();
        let mut origins = BTreeMap::new();
        let mut columns = Vec::new();
        for (name, column) in names.into_iter().zip(table.columns) {
            let mut info = json!({
                "name": name, "label": column.label, "unit": column.unit, "count": table.rows,
                "missing": column.missing, "min": null, "max": null,
            });
            let (kind, data) = match column.data {
                ColumnData::Text(values) => ("string", Buffer::Text(values)),
                ColumnData::Number(values) => ("number", Buffer::Float64(values)),
                ColumnData::DateTime(values) => ("datetime", Buffer::DateTime(values)),
            };
            info["type"] = json!(kind);
            if let Buffer::Float64(values) | Buffer::DateTime(values) = &data {
                let mut min = f64::INFINITY;
                let mut max = f64::NEG_INFINITY;
                let mut finite = false;
                for &value in values {
                    finite |= value.is_finite();
                    if !value.is_nan() {
                        min = min.min(value);
                        max = max.max(value);
                    }
                }
                info["hasFinite"] = json!(finite);
                if min <= max {
                    info["min"] = extreme(min);
                    info["max"] = extreme(max);
                }
                // Plot elapsed seconds while keeping absolute timestamps.
                if kind == "datetime"
                    && let Some(&origin) = values.iter().find(|v| v.is_finite())
                {
                    info["origin"] = json!(origin);
                    origins.insert(format!("root.{name}"), origin);
                }
            }
            let array = load::column(
                FileMetadata {
                    name: file,
                    modified_ms,
                },
                &settings,
                &preamble,
                table.rows,
                column.label,
                column.unit,
                data,
            )
            .map_err(|_| file_error(file, "invalid column size"))?;
            store
                .insert_array(&name, array, OnConflict::Reject)
                .map_err(|error| match error {
                    figlab_core::data::WriteError::Name(error) => name_error(error),
                    _ => file_error(file, "invalid column size"),
                })?;
            columns.push(info);
        }
        Ok(Samples {
            #[cfg(feature = "projects")]
            table_folder: "root".into(),
            file: file.to_owned(),
            project: figlab_io::project::Project {
                store,
                ..figlab_io::project::Project::new(0)
            },
            lines: RefCell::default(),
            bars: None,
            table_bytes,
            origins,
            summary: json!({"settings": settings, "columns": columns}).to_string(),
        })
    }
}

// Decimal GB, as in spec.md 13. Include typed cells, decoded text and
// the additional cost of building the browser summary. Allow 4 KiB for
// each name, store entry, note and JSON objects, plus escaped strings.
fn table_cost(table: &figlab_io::detect::Table, bytes: usize, repeated: usize) -> usize {
    let mut cost = bytes
        .saturating_mul(4)
        .saturating_add(table.metadata.len().saturating_mul(24));
    for column in &table.columns {
        let text = column
            .label
            .as_ref()
            .map_or(0, String::len)
            .saturating_add(column.unit.as_ref().map_or(0, String::len));
        cost = cost
            .saturating_add(4096)
            .saturating_add(table.rows.saturating_mul(24))
            .saturating_add(repeated.saturating_mul(12))
            .saturating_add(text.saturating_mul(32));
    }
    cost
}

fn extreme(value: f64) -> serde_json::Value {
    if value.is_finite() {
        json!(value)
    } else if value.is_sign_positive() {
        json!("inf")
    } else {
        json!("-inf")
    }
}

fn name_error(error: figlab_core::names::NameError) -> JsError {
    JsError::new(&format!(
        "{}: {}",
        error.code(),
        error_summary(error.code())
    ))
}

/// Columns of a single file. Only summaries, visible cells and selected points leave the worker.
#[wasm_bindgen]
pub struct Samples {
    // The displayed columns do not follow local names after a script's cd.
    #[cfg(feature = "projects")]
    table_folder: String,
    file: String,
    project: figlab_io::project::Project,
    lines: RefCell<LineCache>,
    bars: Option<bars::Data>,
    // Conservative cost of this table including room for line indices.
    // The previous table and command data are separate from this estimate.
    table_bytes: usize,
    origins: BTreeMap<String, f64>,
    summary: String,
}

impl Samples {
    fn graph_id(&self) -> &str {
        self.project
            .graphs
            .graphs()
            .first()
            .map_or(GRAPH, |g| g.id.as_str())
    }

    fn text_column(&self, name: &str) -> Option<&[Option<String>]> {
        match self.project.store.data(name).ok()?.samples() {
            Buffer::Text(values) => Some(values),
            _ => None,
        }
    }

    fn selection_error(&self, error: SelectionError) -> JsError {
        match error {
            SelectionError::MissingArray(_) => JsError::new(&format!("E3001: {error}")),
            SelectionError::Line(LineError::LengthMismatch) => {
                JsError::new(&format!("E5003: {error}"))
            }
            _ => file_error(&self.file, error),
        }
    }

    fn date_origin(&self, x: &str) -> Option<f64> {
        let absolute = self.project.store.resolve(x).ok()?;
        self.origins.get(absolute).copied()
    }

    fn origin(&self, x: &str) -> f64 {
        self.date_origin(x).unwrap_or(0.)
    }
}

fn hover_query(text: &str) -> Option<HoverQuery> {
    let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
    HoverQuery::new(
        serde_json::from_value(value.get_mut("bounds")?.take()).ok()?,
        [value["width"].as_f64()?, value["height"].as_f64()?],
        [value["x"].as_f64()?, value["y"].as_f64()?],
        LogAxes {
            x: value["logX"].as_bool()?,
            y: value["logY"].as_bool()?,
        },
        value["unified"].as_bool()?,
    )
}

#[wasm_bindgen]
impl Samples {
    /// The active Quick Plot table shares wasm memory with project files.
    pub fn stored_bytes(&self) -> usize {
        self.project
            .store
            .value_bytes()
            .saturating_add(self.project.history.capacity())
            .saturating_add(
                self.project
                    .procedures
                    .values()
                    .map(Vec::capacity)
                    .sum::<usize>(),
            )
            .saturating_add(self.summary.capacity())
            .saturating_add(self.file.capacity())
    }

    /// Return original samples and their CSS positions for a tooltip.
    /// Series indices follow the order of the visible path pairs.
    pub fn hover(&self, paths_json: &str, query_json: &str) -> Result<String, JsError> {
        let paths: Vec<(&str, &str)> = serde_json::from_str(paths_json)?;
        let query =
            hover_query(query_json).ok_or_else(|| file_error(&self.file, "invalid hover query"))?;
        let hits = if let Some(bars) = &self.bars {
            query
                .bars(bars.arrangement, &bars.visible(&paths)?)
                .ok_or_else(|| file_error(&self.file, "invalid bar geometry"))?
        } else {
            self.lines
                .borrow_mut()
                .hover(&self.project.store, &paths, &query, |x| self.origin(x))
                .map_err(|error| self.selection_error(error))?
        };
        let points: Vec<_> = hits
            .into_iter()
            .map(|(series, point)| {
                json!({
                    "series": series, "index": point.index,
                    "x": point.values[0], "y": point.values[1],
                    "px": point.pixels[0], "py": point.pixels[1],
                })
            })
            .collect();
        Ok(serde_json::to_string(&points)?)
    }

    /// Only column metadata and detected settings, never the source arrays.
    pub fn summary(&self) -> String {
        self.summary.clone()
    }

    /// Encode the visible cells in column order as UTF-8 JSON. Keep absent
    /// cells distinct from text, negative zero and infinite numbers.
    pub fn cells(&self, names: &str, start: usize, count: usize) -> Result<Vec<u8>, JsError> {
        let names: Vec<&str> = serde_json::from_str(names)?;
        let invalid = || JsError::new("Invalid table range");
        if !(1..=256).contains(&count) || !(1..=64).contains(&names.len()) {
            return Err(invalid());
        }
        let range = start..start.checked_add(count).ok_or_else(invalid)?;
        // A single field can occupy most of the file. JSON escaping can
        // expand it sixfold before the buffer is copied out of wasm.
        let mut text_left = 8_usize * 1024 * 1024;
        let mut data = vec![b'['];
        for (index, name) in names.into_iter().enumerate() {
            if index > 0 {
                data.push(b',');
            }
            if let Some(values) = self.text_column(name) {
                let cells = values.get(range.clone()).ok_or_else(invalid)?;
                for value in cells.iter().flatten() {
                    text_left = text_left.checked_sub(value.len()).ok_or_else(|| {
                        file_error(&self.file, "visible text exceeds the 8 MiB table limit")
                    })?;
                }
                serde_json::to_writer(&mut data, cells)?;
            } else {
                let values = self.project.store.array(name).map_err(name_error)?;
                let cells = values
                    .array
                    .values()
                    .get(range.clone())
                    .ok_or_else(invalid)?;
                data.push(b'[');
                for (row, &value) in cells.iter().enumerate() {
                    if row > 0 {
                        data.push(b',');
                    }
                    if value.is_infinite() {
                        serde_json::to_writer(&mut data, if value < 0. { "-inf" } else { "inf" })?;
                    } else {
                        // serde_json writes NaN as null.
                        serde_json::to_writer(&mut data, &value)?;
                    }
                }
                data.push(b']');
            }
        }
        data.push(b']');
        Ok(data)
    }

    /// Create a fresh graph for a drop or a new column selection.
    pub fn create_graph(&self, x: &str, multiple: bool, elapsed: bool) -> Result<String, JsError> {
        let mut graph = Graph::new(self.graph_id(), "60mm", "45mm")?;
        if let Some(origin) = self.date_origin(x) {
            if elapsed {
                graph.axes.bottom.label = format!("{x} (elapsed s)");
            } else {
                graph.axes.x_time_origin =
                    Some(figlab_graph::Axes::calendar_origin(origin).ok_or_else(|| {
                        JsError::new("E4005: use elapsed seconds for this time origin")
                    })?);
            }
        }
        if multiple {
            graph.axes.left.label = "value".into();
        }
        Ok(serde_json::to_string(&Operation::CreateGraph {
            graph,
            replace: false,
        })?)
    }

    /// Check a prospective default line without changing the graph.
    pub fn ascending(&self, x: &str) -> Result<bool, JsError> {
        Ok(self
            .project
            .store
            .array(x)
            .map_err(name_error)?
            .array
            .is_ascending())
    }

    /// Prepare one checked trace in the chosen order.
    pub fn add_trace(&self, x: &str, y: &str, index: usize) -> Result<String, JsError> {
        let horizontal = self
            .project
            .store
            .array(x)
            .map_err(|_| JsError::new("E3001: missing x array"))?;
        let vertical = self
            .project
            .store
            .array(y)
            .map_err(|_| JsError::new("E3001: missing y array"))?;
        LineTrace::new(horizontal.array, vertical.array)
            .map_err(|e| self.selection_error(SelectionError::Line(e)))?;
        let mut trace = Trace::line(y, horizontal.path, vertical.path)?;
        trace.style.color = Color::quick_plot(index);
        Ok(serde_json::to_string(&Operation::AddTrace {
            graph: Name::new(self.graph_id())?,
            trace,
            replace: false,
        })?)
    }

    /// Copy selected pairs into a transferable Float64Array. The main thread
    /// sends array paths and either screen columns or a physical export width.
    pub fn points(
        &self,
        paths_json: &str,
        counts: &mut [u32],
        columns: u32,
        export_width_pt: Option<f64>,
    ) -> Result<Vec<f64>, JsError> {
        let resolution = export_width_pt.map_or(Resolution::Screen { columns }, export_resolution);
        self.select(paths_json, counts, resolution, None, LogAxes::default())
    }

    /// Select an inclusive x window in plot coordinates. Date-time axes use
    /// elapsed seconds. Return the same packed pairs and counts as points.
    pub fn screen_points(
        &self,
        paths_json: &str,
        counts: &mut [u32],
        columns: u32,
        min: f64,
        max: f64,
    ) -> Result<Vec<f64>, JsError> {
        self.select(
            paths_json,
            counts,
            Resolution::Screen { columns },
            Some([min, max]),
            LogAxes::default(),
        )
    }

    /// Select unscaled screen or export pairs for the requested axes. For a log x
    /// axis the limits are base-10 logarithms. Omit both for automatic bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn scaled_points(
        &self,
        paths_json: &str,
        counts: &mut [u32],
        columns: u32,
        x_min: Option<f64>,
        x_max: Option<f64>,
        log_x: bool,
        log_y: bool,
        export_width_pt: Option<f64>,
    ) -> Result<Vec<f64>, JsError> {
        let range = match (x_min, x_max) {
            (Some(min), Some(max)) => Some([min, max]),
            (None, None) => None,
            _ => return Err(file_error(&self.file, "invalid x range")),
        };
        self.select(
            paths_json,
            counts,
            export_width_pt.map_or(Resolution::Screen { columns }, export_resolution),
            range,
            LogAxes { x: log_x, y: log_y },
        )
    }
}

impl Samples {
    fn select(
        &self,
        paths_json: &str,
        counts: &mut [u32],
        resolution: Resolution,
        range: Option<[f64; 2]>,
        axes: LogAxes,
    ) -> Result<Vec<f64>, JsError> {
        let paths: Vec<(&str, &str)> = serde_json::from_str(paths_json)?;
        if paths.len() != counts.len() {
            return Err(JsError::new("Expected one count per line"));
        }
        if let Some(bars) = &self.bars {
            let mut packed = Vec::new();
            let series = bars.visible(&paths)?;
            if !matches!(
                bars.arrangement,
                figlab_core::aggregate::bars::Arrangement::Histogram { .. }
            ) {
                if axes.x {
                    return Err(JsError::new(
                        "E5010: log scale is not possible on a category axis",
                    ));
                }
                if range.is_some() {
                    return Err(JsError::new(
                        "E5010: a coordinate range is not possible on a category axis",
                    ));
                }
            }
            if range.is_none()
                && (axes.x || axes.y)
                && !series
                    .iter()
                    .flat_map(|points| points.iter())
                    .any(|&[x, y]| axes.visible_x(x, y).is_some())
            {
                if bars.partially_hidden(paths.len()) {
                    counts.fill(0);
                    return Ok(packed.into_flattened());
                }
                return Err(JsError::new(
                    "log scale needs positive data on each log axis",
                ));
            }
            for (count, points) in counts.iter_mut().zip(series) {
                *count = u32::try_from(points.len())?;
                packed.extend_from_slice(points);
            }
            return Ok(packed.into_flattened());
        }
        let lines = self
            .lines
            .borrow_mut()
            .select_scaled(&self.project.store, &paths, resolution, range, axes, |x| {
                self.origin(x)
            })
            .map_err(|error| self.selection_error(error))?;
        for (count, line) in counts.iter_mut().zip(&lines) {
            *count = u32::try_from(line.len())?;
        }
        let mut iter = lines.into_iter();
        let mut packed = iter.next().unwrap_or_default();
        packed.extend(iter.flatten());
        Ok(packed.into_flattened())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_and_plot_share_the_stored_text_and_absolute_timestamps() {
        let bytes = b"time,category,value\n1970-01-01T00:01:00,low,1\n1970-01-01T00:01:01,,2\n1970-01-01T00:01:02,high,3\n";
        let samples = CsvInput(bytes.to_vec(), IMPORT_LIMIT)
            .finish("scan.csv", 42)
            .unwrap();
        let time = samples.project.store.data("time").unwrap();
        let Buffer::DateTime(data) = time.samples() else {
            panic!()
        };
        let plot = samples.project.store.array("time").unwrap().array;
        assert_eq!(data.as_ptr(), plot.values().as_ptr());
        assert_eq!(samples.origin("root.time"), 60.);
        let text = samples.project.store.data("category").unwrap();
        assert!(text.note_lines().next().unwrap().contains("scan.csv"));
        let cells = samples
            .cells(r#"["time","category","value"]"#, 1, 2)
            .unwrap();
        let table: serde_json::Value = serde_json::from_slice(&cells).unwrap();
        assert_eq!(table, json!([[61., 62.], [null, "high"], [2., 3.]]));
    }

    #[test]
    fn number_repeated_labels_without_taking_a_later_name() {
        let bytes = b"x,rate,/s,rate,/s,Col4,col4_2\r\n0,1,2,3,4,5,6\r\n1,7,8,9,10,11,12\r\n";
        let samples = CsvInput(bytes.to_vec(), IMPORT_LIMIT)
            .finish("data.csv", 0)
            .unwrap();
        let summary: serde_json::Value = serde_json::from_str(&samples.summary()).unwrap();
        let columns = summary["columns"].as_array().unwrap();
        let names = columns
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            ["x", "rate", "col3", "col4_3", "col5", "Col4", "col4_2"]
        );
        assert_eq!(columns[3]["label"], "rate");
        assert_eq!(columns[4]["label"], "/s");
        assert_eq!(columns[1]["min"], 1.0);
        assert_eq!(columns[3]["min"], 3.0);
    }

    #[test]
    fn apply_panel_choices_and_report_the_result() {
        let bytes = b"// comment\nmetadata\na;a\n1,5;none\n2,5;5\n";
        let input = CsvInput(bytes.to_vec(), IMPORT_LIMIT);
        let samples = input
            .finish_with(
                "demo",
                42,
                r#"{
            "sep":"semicolon", "encoding":"utf8", "header":1, "skip":1,
            "decimal":"comma", "comment":"//", "missing":["none"], "names":["x","y"]
        }"#,
            )
            .unwrap();
        let summary: serde_json::Value = serde_json::from_str(&samples.summary()).unwrap();
        assert_eq!(
            summary["settings"],
            json!({
                "sep":"semicolon", "encoding":"utf8", "bom":false, "header":1,
                "skip":1, "decimal":"comma", "comment":"//", "missing":["none"]
            })
        );
        assert_eq!(summary["columns"][0]["name"], "x");
        assert_eq!(summary["columns"][0]["label"], "a");
        assert_eq!(summary["columns"][0]["min"], 1.5);
        assert_eq!(summary["columns"][1]["missing"], 1);
    }

    #[test]
    fn quick_plot_budget_reserves_repeated_notes_and_summary() {
        let input = CsvInput(b"a,b,c\n1,2,3\n".to_vec(), IMPORT_LIMIT);
        let overrides = json!({"missing": ["z".repeat(100_000)]}).to_string();
        let samples = input.finish_with("data.csv", 0, &overrides).unwrap();
        assert!(samples.stored_bytes() >= 400_024);
    }

    #[test]
    fn reject_expansion_before_building_column_summaries() {
        let mut table = figlab_io::detect::detect_table(b"x,y\n1,2\n", "a").unwrap();
        table.rows = 10_000_000;
        let cost = table_cost(&table, 100_000_000, 20);
        assert!((800_000_000..IMPORT_LIMIT).contains(&cost));
        assert!(table_cost(&table, 1, usize::MAX) > IMPORT_LIMIT);
        table.rows = usize::MAX;
        assert!(table_cost(&table, 1, 1) > IMPORT_LIMIT);
    }
}
