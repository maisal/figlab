//! Resolve a saved graph's overlay in the compute worker.
use super::Samples;
use figlab_core::fit::stored_overlay;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
impl Samples {
    /// Return 1,025 interleaved xy pairs. A nonfinite Y breaks the line.
    #[wasm_bindgen(js_name = fitOverlay)]
    pub fn fit_overlay(&self, path: &str) -> Result<Vec<f64>, JsError> {
        stored_overlay(&self.project.store, path)
            .map_err(|error| JsError::new(&format!("{}: {error}", error.code())))
    }
}

#[cfg(test)]
mod tests {
    use crate::{CsvInput, IMPORT_LIMIT};
    use figlab_core::store::{OnConflict::Reject, Variable};
    use serde_json::Value;

    #[test]
    fn stored_curve_matches_the_quick_fit_response() {
        let bytes = b"x,y\n0,2\n1,5\n2,8\n3,11\n";
        let mut samples = CsvInput(bytes.to_vec(), IMPORT_LIMIT)
            .finish("line.csv", 0)
            .unwrap();
        let live = samples
            .quick_fit(r#"{"x":"x","y":"y","model":"line","range":[0,3]}"#, None)
            .unwrap();
        let json: Value = serde_json::from_str(&live).unwrap();
        let store = &mut samples.project.store;
        store.create_folder("fit1", Reject).unwrap();
        store
            .insert_variable("fit1.model_name", Variable::Text("line".into()), Reject)
            .unwrap();
        for (name, value) in [("range_min", 0.), ("range_max", 3.), ("a", 2.), ("b", 3.)] {
            store
                .insert_variable(&format!("fit1.{name}"), Variable::Number(value), Reject)
                .unwrap();
        }
        let saved = samples.fit_overlay("root.fit1").unwrap();
        assert_eq!(serde_json::to_value(&saved).unwrap(), json["curve"]);
    }
}
