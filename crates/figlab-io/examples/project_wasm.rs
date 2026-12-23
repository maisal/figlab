//! Check the project codec outside the application bundle.
#![cfg(target_arch = "wasm32")]

mod project_fixture;

/// Return every path and file byte for comparison with the native example.
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn round_trip() -> String {
    project_fixture::round_trip()
}
