//! Host-driven imports. No sample buffers cross the worker boundary.

use super::{CsvInput, functions::FunctionSession};
use figlab_runner::{Import, Input};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct PendingImport(pub(super) Import);

#[wasm_bindgen]
impl FunctionSession {
    /// A single worker session owns saved procedures and imported arrays.
    pub fn start_import(&self, command: &str, occupied: usize) -> Result<PendingImport, JsError> {
        let mut pending = self.0.start_import(command.as_bytes())?;
        pending.reserve(occupied);
        Ok(PendingImport(pending))
    }

    /// The only operation that can change the active session. Return paths
    /// for the editor without sending the arrays back to the main thread.
    pub fn finish_import(&mut self, pending: PendingImport) -> Result<Vec<String>, JsError> {
        pending.0.commit(&mut self.0)?;
        Ok(self.0.store().index().entries.into_keys().collect())
    }
}

#[wasm_bindgen]
impl PendingImport {
    pub fn source(&self) -> String {
        self.0.source().to_owned()
    }

    pub fn pattern(&self) -> Option<String> {
        self.0.pattern().map(str::to_owned)
    }

    pub fn select(&mut self, names: Vec<String>) -> Result<(), JsError> {
        self.0.select(names)?;
        Ok(())
    }

    pub fn next_file(&self) -> Option<String> {
        self.0.next_file().map(str::to_owned)
    }

    pub fn input_limit(&self) -> usize {
        self.0.input_limit()
    }

    pub fn push(&mut self, input: CsvInput, modified_ms: i64) -> Result<(), JsError> {
        self.0.push(Input {
            bytes: input.0,
            modified_ms,
        })?;
        Ok(())
    }

    pub fn failure(&self, reason: &str) -> String {
        self.0.failure(reason).to_string()
    }
}
