//! Browser entry point for the compute worker (spec.md Section 4).

use wasm_bindgen::prelude::*;

use figlab_core::{
    line::{LineError, LineTrace, Resolution},
    store::{OnConflict, Store},
};
use figlab_graph::{Graph, Name, Operation, Trace};
use figlab_io::{FileMetadata, ImportError, import_csv};
use figlab_runner::{
    error_summary,
    points::{SelectionError, export_resolution, select_lines},
};

/// Identify the loaded module when checking a production build.
#[wasm_bindgen]
pub fn package_name() -> String {
    env!("CARGO_PKG_NAME").to_owned()
}

const GRAPH: &str = "fig1";

fn file_error(file: &str, reason: impl std::fmt::Display) -> JsError {
    JsError::new(&format!("E5007: cannot read or write '{file}': {reason}"))
}

/// Storage for slices of one dropped file. JavaScript copies each slice
/// directly into this allocation in the compute worker.
#[wasm_bindgen]
pub struct CsvInput(Vec<u8>);

#[wasm_bindgen]
impl CsvInput {
    /// Reserve one contiguous input for the M2 CSV reader.
    #[wasm_bindgen(constructor)]
    pub fn new(size: usize) -> Result<Self, JsError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| JsError::new("the file is too large"))?;
        bytes.resize(size, 0);
        Ok(Self(bytes))
    }

    /// Byte offset of the input in compute memory.
    pub fn address(&self) -> usize {
        self.0.as_ptr() as usize
    }

    /// Consume the file, keeping the arrays only in this worker.
    pub fn finish(self, file: &str, modified_ms: i64) -> Result<Samples, JsError> {
        let mut store = Store::default();
        let metadata = FileMetadata {
            name: file,
            modified_ms,
        };
        let csv = import_csv(&mut store, self.0.as_slice(), metadata, OnConflict::Reject).map_err(
            |error| match error {
                ImportError::File { reason, file } => file_error(&file, reason),
                ImportError::Name(e) => {
                    JsError::new(&format!("{}: {}", e.code(), error_summary(e.code())))
                }
            },
        )?;
        let [x, y, ..] = csv.columns.as_slice() else {
            return Err(file_error(file, "a line plot needs two numeric columns"));
        };
        Ok(Samples {
            file: file.to_owned(),
            store,
            columns: [x.clone(), y.clone()],
        })
    }
}

/// Imported samples and the first two column names for a Quick Plot.
#[wasm_bindgen]
pub struct Samples {
    file: String,
    store: Store,
    columns: [String; 2],
}

impl Samples {
    fn selection_error(&self, error: SelectionError) -> JsError {
        match error {
            SelectionError::MissingArray(_) => JsError::new(&format!("E3001: {error}")),
            SelectionError::Line(LineError::LengthMismatch) => {
                JsError::new(&format!("E5003: {error}"))
            }
            _ => file_error(&self.file, error),
        }
    }
}

#[wasm_bindgen]
impl Samples {
    /// First operation for a new drop. Wait for its reply before adding the trace.
    pub fn create_graph(&self) -> Result<String, JsError> {
        Ok(serde_json::to_string(&Operation::CreateGraph {
            graph: Graph::new(GRAPH, "60mm", "45mm")?,
            replace: false,
        })?)
    }

    /// Plot the second column against the first.
    pub fn add_trace(&self) -> Result<String, JsError> {
        let [x, y] = &self.columns;
        let horizontal = self
            .store
            .array(x)
            .map_err(|_| JsError::new("E3001: missing x array"))?;
        let vertical = self
            .store
            .array(y)
            .map_err(|_| JsError::new("E3001: missing y array"))?;
        LineTrace::new(horizontal.array, vertical.array)
            .map_err(|e| self.selection_error(SelectionError::Line(e)))?;
        let trace = Trace::line(y, horizontal.path, vertical.path)?;
        Ok(serde_json::to_string(&Operation::AddTrace {
            graph: Name::new(GRAPH)?,
            trace,
            replace: false,
        })?)
    }

    /// Copy selected pairs into a transferable Float64Array. The main thread
    /// sends array paths and either screen columns or a physical export width.
    pub fn points(
        &self,
        x: &str,
        y: &str,
        columns: u32,
        export_width_pt: Option<f64>,
    ) -> Result<Vec<f64>, JsError> {
        let resolution = export_width_pt.map_or(Resolution::Screen { columns }, export_resolution);
        let mut lines = select_lines(&self.store, &[(x, y)], resolution)
            .map_err(|error| self.selection_error(error))?;
        Ok(lines.remove(0).into_flattened())
    }
}
