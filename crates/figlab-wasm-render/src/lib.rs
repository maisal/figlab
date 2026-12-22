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
        let count = u32::try_from(points.len() / 2)?;
        self.draw_lines(graph, points, &[count])
    }

    /// Draw packed xy pairs with one pair count per trace in graph order.
    /// Read the returned FLDG offset before drawing again or freeing the renderer.
    pub fn draw_lines(
        &mut self,
        graph: &str,
        points: Vec<f64>,
        counts: &[u32],
    ) -> Result<usize, JsError> {
        let figure = self.figure(graph, &points, counts)?;
        self.draw = figure.encode()?;
        Ok(self.draw.as_ptr() as usize)
    }

    /// Size of the current FLDG data, in bytes.
    pub fn draw_len(&self) -> usize {
        self.draw.len()
    }

    /// Export from a fresh point selection at SVG resolution.
    pub fn export_svg(&self, graph: &str, points: Vec<f64>) -> Result<String, JsError> {
        let count = u32::try_from(points.len() / 2)?;
        self.export_svg_lines(graph, points, &[count])
    }

    /// Export packed xy pairs selected at SVG resolution, in graph order.
    pub fn export_svg_lines(
        &self,
        graph: &str,
        points: Vec<f64>,
        counts: &[u32],
    ) -> Result<String, JsError> {
        Ok(svg(&self.figure(graph, &points, counts)?)?)
    }
}

impl Renderer {
    fn figure(
        &self,
        graph: &str,
        points: &[f64],
        counts: &[u32],
    ) -> Result<figlab_draw::Figure, JsError> {
        let graph: Graph = serde_json::from_str(graph)?;
        if counts.len() != graph.traces().len() {
            return Err(figlab_render::RenderError::TraceCount.into());
        }
        let (mut pairs, remainder) = points.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err(JsError::new("Expected complete xy pairs"));
        }
        // Borrow the parts of the wasm input. A gap is not a trace boundary.
        let mismatch = || JsError::new("Trace counts do not match the xy pairs");
        let mut lines = Vec::with_capacity(counts.len());
        for &count in counts {
            let (line, rest) = pairs
                .split_at_checked(count as usize)
                .ok_or_else(mismatch)?;
            lines.push(line);
            pairs = rest;
        }
        if !pairs.is_empty() {
            return Err(mismatch());
        }
        Ok(layout(&graph, &lines, &self.shaper)?)
    }
}
