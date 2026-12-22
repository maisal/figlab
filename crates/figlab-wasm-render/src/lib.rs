//! Browser entry point for rendering on the main thread (spec.md Section 4).

use wasm_bindgen::prelude::*;

use figlab_graph::Graph;
use figlab_render::{TextShaper, layout, svg};

/// Identify the loaded module when checking a production build.
#[wasm_bindgen]
pub fn package_name() -> String {
    env!("CARGO_PKG_NAME").to_owned()
}

/// Apply an operation without mutating the caller's graph model.
#[wasm_bindgen]
pub fn apply_operation(model: &str, operation: &str) -> Result<String, JsError> {
    let (updated, _) = figlab_graph::apply(
        &serde_json::from_str(model)?,
        serde_json::from_str(operation)?,
    )?;
    Ok(serde_json::to_string(&updated)?)
}

/// Use the physical plot width for the export point request.
#[wasm_bindgen]
pub fn plot_width(graph: &str) -> Result<f64, JsError> {
    Ok(serde_json::from_str::<Graph>(graph)?.size.plot_width.pt())
}

/// One shaper and a reusable draw buffer owned by the main thread.
#[wasm_bindgen]
pub struct Renderer {
    shaper: TextShaper,
    draw: Vec<u8>,
}

#[wasm_bindgen]
impl Renderer {
    /// Load the bundled Arimo Regular font once.
    #[wasm_bindgen(constructor)]
    pub fn new(font: Vec<u8>) -> Result<Self, JsError> {
        Ok(Self {
            shaper: TextShaper::from_arimo(font)?,
            draw: Vec::new(),
        })
    }

    /// Lay out one M2 trace and return the byte offset of the FLDG data.
    /// This offset is valid until the next draw or the renderer is freed.
    pub fn draw(&mut self, graph: &str, points: Vec<f64>) -> Result<usize, JsError> {
        let figure = layout(
            &serde_json::from_str(graph)?,
            &[pairs(&points)?],
            &self.shaper,
        )?;
        self.draw = figure.encode()?;
        Ok(self.draw.as_ptr() as usize)
    }

    /// Size of the current FLDG data, in bytes.
    pub fn draw_len(&self) -> usize {
        self.draw.len()
    }

    /// Export from a fresh point selection at SVG resolution.
    pub fn export_svg(&self, graph: &str, points: Vec<f64>) -> Result<String, JsError> {
        let figure = layout(
            &serde_json::from_str(graph)?,
            &[pairs(&points)?],
            &self.shaper,
        )?;
        Ok(svg(&figure)?)
    }
}

fn pairs(points: &[f64]) -> Result<&[[f64; 2]], JsError> {
    let (pairs, remainder) = points.as_chunks();
    if !remainder.is_empty() {
        return Err(JsError::new("Expected complete xy pairs"));
    }
    Ok(pairs)
}
