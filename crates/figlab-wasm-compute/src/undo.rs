//! A checkpoint stays in the worker. The page owns the matching graph and
//! history. The disk revision and function files survive undo and redo.
use super::{Graph, IMPORT_LIMIT, Samples, Store, bars::PreparedBars, table_write};
use std::{collections::BTreeSet, mem::swap};
use wasm_bindgen::prelude::*;

const MAX_UNDO: usize = 100_000_000;

/// A reversible data change. Store snapshots share immutable sample buffers.
#[wasm_bindgen]
pub struct DataCheckpoint {
    store: Store,
    sources: BTreeSet<String>,
    file: String,
    table_folder: String,
    table_bytes: usize,
    summary: String,
}

#[wasm_bindgen]
impl Samples {
    /// A command can commit an array before the plot can use it. Preserve
    /// such states in history without preparing an invalid line cache.
    pub fn check_plot(&self, graph: &str) -> Result<(), JsError> {
        table_write::validate(&self.project.store, &serde_json::from_str(graph)?)
    }

    /// Quick Plot may defer writing the fit folder. Reserve the full
    /// curve and residual arrays plus the fixed allowance from the runner.
    pub fn fit_reserve(&self, path: &str) -> usize {
        let Ok(y) = self.project.store.data(path) else {
            return MAX_UNDO;
        };
        let figlab_core::shaped::Shape::Vector(n) = y.shape() else {
            return MAX_UNDO;
        };
        let unit = y.coordinates()[0].as_ref().map_or(0, |a| a.unit.len());
        let metadata = y.unit().len().saturating_add(unit).saturating_mul(2);
        n.saturating_mul(2 * size_of::<f64>())
            .saturating_add(metadata)
            .saturating_add(256 * 1024)
    }

    /// Charge the buffers even if an undo step changes only one scalar.
    pub fn undo_bytes(&self) -> usize {
        let data = self
            .project
            .store
            .snapshot_bytes()
            .saturating_add(self.summary.capacity())
            .saturating_add(self.file.capacity())
            .saturating_add(self.table_folder.capacity())
            .saturating_add(256);
        self.project.sources.iter().fold(data, |bytes, name| {
            bytes.saturating_add(128).saturating_add(name.capacity())
        })
    }

    /// The caller reserves worker metadata and any other live checkpoints.
    pub fn checkpoint(&self, budget: usize) -> Option<DataCheckpoint> {
        let budget = budget.min(MAX_UNDO);
        if self.undo_bytes() > budget {
            return None;
        }
        let (store, _) = self.project.store.snapshot(budget)?;
        Some(DataCheckpoint {
            store,
            sources: self.project.sources.clone(),
            file: self.file.clone(),
            table_folder: self.table_folder.clone(),
            table_bytes: self.table_bytes,
            summary: self.summary.clone(),
        })
    }

    /// Check the graph and prepare its cache against the target arrays before
    /// swapping anything. On success the same token holds the inverse edit.
    /// A returned graph operation refreshes derived bar labels or bin width.
    pub fn restore_checkpoint(
        &mut self,
        target: &mut DataCheckpoint,
        graph: Option<String>,
        budget: usize,
    ) -> Result<Option<String>, JsError> {
        let available = budget
            .min(IMPORT_LIMIT)
            .checked_sub(self.stored_bytes().max(self.table_bytes))
            .ok_or_else(|| JsError::new("E5007: restore exceeds the memory budget"))?;
        if self.undo_bytes() > MAX_UNDO {
            return Err(JsError::new("E5007: inverse exceeds the undo budget"));
        }
        let mut bars = None;
        let mut operation = None;
        if let Some(text) = graph {
            let graph: Graph = serde_json::from_str(&text)?;
            table_write::validate(&target.store, &graph)?;
            for folder in graph
                .traces()
                .iter()
                .filter_map(|trace| trace.overlay.as_ref())
            {
                figlab_core::fit::stored_overlay(&target.store, folder.as_str())
                    .map_err(|e| JsError::new(&format!("{}: {e}", e.code())))?;
            }
            if graph.axes.bars.is_some() {
                let mut pending = PreparedBars::from_graph(&target.store, graph, available)?;
                operation = pending.operations().pop();
                bars = Some(pending);
            }
        }

        swap(&mut self.project.store, &mut target.store);
        swap(&mut self.project.sources, &mut target.sources);
        swap(&mut self.file, &mut target.file);
        swap(&mut self.table_folder, &mut target.table_folder);
        swap(&mut self.table_bytes, &mut target.table_bytes);
        swap(&mut self.summary, &mut target.summary);
        self.refresh_plot_data();
        self.set_bars(bars);
        Ok(operation)
    }
}
