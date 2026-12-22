//! Test-only wasm entry points. The browser build never links the test data.
mod suite;
use wasm_bindgen::prelude::*;

/// Run all certified problems with analytic and numerical gradients.
#[wasm_bindgen]
pub fn reference() -> Vec<u8> {
    suite::reference()
}

/// Time one fit with the same settings on each call.
#[wasm_bindgen]
pub fn gaussian() -> Vec<u8> {
    suite::gaussian()
}
