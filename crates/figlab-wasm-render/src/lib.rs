//! Browser entry point for rendering on the main thread (spec.md Section 4).

use wasm_bindgen::prelude::*;

/// Identify the loaded module when checking a production build.
#[wasm_bindgen]
pub fn package_name() -> String {
    env!("CARGO_PKG_NAME").to_owned()
}
