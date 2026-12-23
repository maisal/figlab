//! Saved project functions live on the compute side. The language worker
//! receives ordered argument names and the same plain text as script help.

use super::file_error;
use figlab_runner::Session;
use serde_json::json;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

/// Stage bytes from one project save. Keep invalid UTF-8 for the parser.
#[derive(Default)]
#[wasm_bindgen]
pub struct FunctionFiles {
    pub(super) sources: BTreeMap<String, Vec<u8>>,
}

#[wasm_bindgen]
impl FunctionFiles {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: String, bytes: Vec<u8>) -> Result<(), JsError> {
        if self.sources.contains_key(&name) {
            return Err(file_error(&name, "duplicate function file"));
        }
        self.sources.insert(name, bytes);
        Ok(())
    }
}

/// The active session is unchanged if reading or checking a save fails.
#[derive(Default)]
#[wasm_bindgen]
pub struct FunctionSession(pub(super) Session);

#[wasm_bindgen]
impl FunctionSession {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Check the entire incoming snapshot before reading any Blob.
    pub fn procedure_budget(&self) -> usize {
        self.0.procedure_budget()
    }

    /// Blob sizes are JS numbers. Reject an invalid size before reducing it
    /// to wasm32 so an oversized file cannot wrap to a small allocation.
    pub fn procedure_memory(source_bytes: f64) -> Option<usize> {
        let size = source_bytes as usize;
        if size as f64 != source_bytes {
            return None;
        }
        figlab_runner::procedure_memory(size)
    }

    pub fn replace(&mut self, files: &mut FunctionFiles) -> Result<String, JsError> {
        let files = std::mem::take(files);
        self.0
            .replace_functions(files.sources)
            .map_err(|e| JsError::new(&e.to_string()))?;
        Ok(self.index())
    }

    pub fn index(&self) -> String {
        let catalog = self.0.help();
        let entries: Vec<_> = catalog
            .functions()
            .map(|f| {
                json!({
                    "kind": "function",
                    "path": f.name,
                    "inputs": f.inputs.iter().map(|a| &a.name).collect::<Vec<_>>(),
                    "params": f.parameters.iter().map(|a| &a.name).collect::<Vec<_>>(),
                    "help": catalog.lookup(&f.name).unwrap().to_string(),
                })
            })
            .collect();
        serde_json::to_string(&entries).unwrap()
    }
}
