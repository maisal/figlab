//! The language conformance tests on wasm. Built separately from the app.
#![cfg(target_arch = "wasm32")]

mod conformance;
mod script;

use figlab_lang::parser::FileKind;
use std::path::Path;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// The host lists and validates fixture keys only for execution cases.
    pub type Host;

    #[wasm_bindgen(method, catch)]
    fn fixtures(this: &Host) -> Result<Fixtures, JsValue>;

    /// A reader bound to one validated path by the host.
    pub type Reader;

    #[wasm_bindgen(method, catch)]
    fn read(this: &Reader) -> Result<Vec<u8>, JsValue>;
}

/// One virtual project. Each case consumes a fresh instance.
#[wasm_bindgen]
#[derive(Default)]
pub struct Fixtures(conformance::Sources);

#[wasm_bindgen]
impl Fixtures {
    /// Start with no sources.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a directory even if it contains no files.
    pub fn source(&mut self, name: String) {
        self.0.entry(name).or_default();
    }

    /// Share the native host's lazy read contract. An existing file that
    /// fails to open must never satisfy an expected missing-file error.
    pub fn file(&mut self, source: String, name: String, reader: Reader) {
        let path = format!("{source}/{name}");
        self.0.entry(source).or_default().insert(
            name,
            Box::new(move || {
                reader
                    .read()
                    .map_err(|e| format!("cannot read fixture {path}: {e:?}"))
            }),
        );
    }
}

/// Compare this script against its expected result with the CLI checker.
/// Return ordered [name, SVG] pairs as JSON for the native byte comparison.
#[wasm_bindgen]
pub fn check(path: &str, bytes: &[u8], expected: &[u8], host: Host) -> Result<String, String> {
    let path = Path::new(path);
    let kind = match path.extension().and_then(|s| s.to_str()) {
        Some("figc") => FileKind::Command,
        Some("figf") => FileKind::Function,
        _ => return Err("expected a .figc or .figf file".into()),
    };
    let mut exports = Vec::new();
    conformance::check(path, kind, bytes, expected, Some(&mut exports), || {
        host.fixtures()
            .map(|f| f.0)
            .map_err(|e| format!("cannot list fixtures: {e:?}"))
    })?;
    serde_json::to_string(&exports).map_err(|e| e.to_string())
}
