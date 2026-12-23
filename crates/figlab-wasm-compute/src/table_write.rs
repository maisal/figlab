//! Check the whole paste, including the active graph, before publishing data.
use super::{Graph, Samples, Store, commands::Command, name_error};
use figlab_runner::points::calendar_matches;
use wasm_bindgen::prelude::*;

pub(super) fn validate(store: &Store, graph: &Graph) -> Result<(), JsError> {
    if !calendar_matches(store, graph, None) {
        return Err(JsError::new(
            "E4005: the edit would change the calendar origin",
        ));
    }
    if graph.axes.bars.is_none() {
        for trace in graph.traces() {
            let x = store.array(trace.x.as_str()).map_err(name_error)?.array;
            let y = store.array(trace.y.as_str()).map_err(name_error)?.array;
            if !x.is_ascending() || x.len() != y.len() {
                return Err(JsError::new(
                    "E4005: lines need ascending X and matching lengths",
                ));
            }
        }
    }
    Ok(())
}

#[wasm_bindgen]
impl Samples {
    /// Apply multiple typed assignments as one GUI action. The main thread
    /// receives the replacement operation if the bar labels or width changed.
    pub fn table_edit(
        &mut self,
        commands: &str,
        graph: Option<String>,
        budget: Option<usize>,
    ) -> Result<String, JsError> {
        let current: Option<Graph> = graph.as_deref().map(serde_json::from_str).transpose()?;
        let store = &self.project.store;
        // Project saves charge the parsed procedure set. A newer set may
        // already be live in the worker while it waits for the next save.
        let procedures = self.project.procedures.values().fold(0usize, |n, bytes| {
            n.saturating_add(
                figlab_runner::procedure_memory(bytes.len())
                    .unwrap_or(usize::MAX)
                    .saturating_sub(bytes.capacity()),
            )
        });
        let limit = super::IMPORT_LIMIT
            .saturating_sub(procedures)
            .min(budget.unwrap_or(super::IMPORT_LIMIT));
        let other = self
            .stored_bytes()
            .saturating_sub(store.value_bytes())
            .saturating_add(super::IMPORT_LIMIT - limit);
        let (mut staged, retained) =
            figlab_runner::stage_table(store, &mut Command::default(), commands.as_bytes(), other)?;
        let budget = limit.saturating_sub(retained);
        for saved in self.project.graphs.graphs() {
            let affected = saved.traces().iter().any(|trace| {
                [trace.x.as_str(), trace.y.as_str()].iter().any(|path| {
                    match (store.data(path), staged.data(path)) {
                        (Ok(a), Ok(b)) => !std::ptr::eq(a.samples(), b.samples()),
                        (Err(_), Ok(_)) => true,
                        _ => false,
                    }
                })
            });
            if affected && current.as_ref().is_none_or(|g| g.id != saved.id) {
                validate(&staged, saved)?;
                if saved.axes.bars.is_some() {
                    let remaining = super::IMPORT_LIMIT
                        .saturating_sub(other)
                        .saturating_sub(retained)
                        .saturating_sub(staged.value_bytes());
                    figlab_runner::bars::for_graph(&staged, saved, remaining)
                        .map_err(|e| JsError::new(&format!("{}: {}", e.code, e.message)))?;
                }
            }
        }
        if let Some(g) = &current {
            validate(&staged, g)?;
        }
        std::mem::swap(&mut self.project.store, &mut staged);
        // The commit reply must be able to describe the new columns.
        if let Err(error) = self.table_index(false, budget) {
            std::mem::swap(&mut self.project.store, &mut staged);
            return Err(error);
        }
        let mut operation = "null".to_owned();
        if current.is_some_and(|g| g.axes.bars.is_some())
            && let Some(graph) = graph
        {
            match self.prepare_graph_bars(&graph, Some(budget)) {
                Ok(mut bars) => {
                    if let Some(op) = bars.operations().pop() {
                        operation = op;
                    }
                    self.set_bars(Some(bars));
                }
                Err(error) => {
                    std::mem::swap(&mut self.project.store, &mut staged);
                    return Err(error);
                }
            }
        } else {
            self.set_bars(None);
        }
        self.refresh_plot_data();
        Ok(format!(r#"{{"changed":true,"operation":{operation}}}"#))
    }
}
