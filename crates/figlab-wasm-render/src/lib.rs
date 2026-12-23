//! Browser entry point for rendering on the main thread (spec.md Section 4).

use wasm_bindgen::prelude::*;

use figlab_graph::Graph;
use figlab_render::{TextShaper, draw_fit, layout_defined, layout_scaled, svg};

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
    bounds: Option<[f64; 4]>,
}

#[wasm_bindgen]
impl Renderer {
    /// Load the bundled Arimo Regular font once.
    #[wasm_bindgen(constructor)]
    pub fn new(font: Vec<u8>) -> Result<Self, JsError> {
        Ok(Self {
            shaper: TextShaper::from_arimo(font)?,
            draw: Vec::new(),
            bounds: None,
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
        self.draw_view(graph, points, counts, &[])
    }

    /// Draw automatic ranges (empty bounds) or `[x_min, x_max, y_min, y_max]`.
    /// The offset has the same lifetime as the one from `draw_lines`.
    pub fn draw_view(
        &mut self,
        graph: &str,
        points: Vec<f64>,
        counts: &[u32],
        bounds: &[f64],
    ) -> Result<usize, JsError> {
        self.draw_scaled(graph, points, counts, bounds, false, false, None)
    }

    /// Draw unscaled points with optional log axes. Bounds use log10 units
    /// on each log axis, including the values returned by `view_bounds`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_scaled(
        &mut self,
        graph: &str,
        points: Vec<f64>,
        counts: &[u32],
        bounds: &[f64],
        log_x: bool,
        log_y: bool,
        fit: Option<Vec<f64>>,
    ) -> Result<usize, JsError> {
        let graph: Graph = serde_json::from_str(graph)?;
        let lines = unpack(&points, counts)?;
        let (mut figure, effective) =
            layout_scaled(&graph, &lines, &self.shaper, bounds, [log_x, log_y])?;
        if let Some(curve) = fit {
            // Saved fits are packed in visible trace order. Keep the curves
            // separate so the last point never joins the next trace.
            for series in curve.chunks(2 * 1025) {
                draw_fit(&mut figure, series, effective, [log_x, log_y])?;
            }
        }
        self.draw = figure.encode()?;
        self.bounds = Some(effective);
        Ok(self.draw.as_ptr() as usize)
    }

    /// The last successful draw's data bounds, empty before the first draw.
    pub fn view_bounds(&self) -> Vec<f64> {
        self.bounds.map_or_else(Vec::new, |bounds| bounds.to_vec())
    }

    /// Size of the current FLDG data, in bytes.
    pub fn draw_len(&self) -> usize {
        self.draw.len()
    }

    /// Export from a fresh point selection at SVG resolution.
    pub fn export_svg(&self, graph: &str, points: Vec<f64>) -> Result<String, JsError> {
        let count = u32::try_from(points.len() / 2)?;
        self.export_svg_lines(graph, points, &[count], None)
    }

    /// Export packed xy pairs selected at SVG resolution, in visible trace order.
    pub fn export_svg_lines(
        &self,
        graph: &str,
        points: Vec<f64>,
        counts: &[u32],
        fit: Option<Vec<f64>>,
    ) -> Result<String, JsError> {
        let graph: Graph = serde_json::from_str(graph)?;
        let lines = unpack(&points, counts)?;
        let (mut figure, bounds) = layout_defined(&graph, &lines, &self.shaper)?;
        if let Some(curve) = fit {
            for series in curve.chunks(2 * 1025) {
                draw_fit(&mut figure, series, bounds, graph.axes.logs())?;
            }
        }
        Ok(svg(&figure)?)
    }
}

fn unpack<'a>(points: &'a [f64], counts: &[u32]) -> Result<Vec<&'a [[f64; 2]]>, JsError> {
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
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_uses_saved_log_scales_for_export_and_breaks_at_gaps() {
        let graph = include_str!("../../../tests/graph/figure.json")
            .replace("\"linear\"", "\"log\"")
            .replace("\"auto\", \"label\"", "[0,2], \"label\"");
        let font = include_bytes!("../../../web/public/fonts/Arimo-Regular.ttf");
        let mut renderer = Renderer::new(font.to_vec()).unwrap();
        let data = vec![1., 1., 100., 100.];
        let curve = vec![
            0.1,
            1.,
            10.,
            1.,
            20.,
            0.,
            30.,
            f64::NAN,
            50.,
            10.,
            1000.,
            10.,
        ];
        let view = [0., 1., 0., 1.];
        renderer
            .draw_scaled(
                &graph,
                data.clone(),
                &[2],
                &view,
                true,
                true,
                Some(curve.clone()),
            )
            .unwrap();
        let export = |points| {
            renderer
                .export_svg_lines(&graph, data.clone(), &[2], Some(points))
                .unwrap()
        };
        let svg = export(curve);
        assert_eq!(svg.matches("#be3050").count(), 2);
        assert_eq!(
            svg,
            export(vec![1., 1., 10., 1., 20., f64::NAN, 50., 10., 100., 10.])
        );
        assert_eq!(renderer.view_bounds(), view);
    }

    #[test]
    fn screen_bounds_follow_draws_and_survive_export() {
        let graph = include_str!("../../../tests/graph/figure.json");
        let font = include_bytes!("../../../web/public/fonts/Arimo-Regular.ttf");
        let mut renderer = Renderer::new(font.to_vec()).unwrap();
        assert!(renderer.view_bounds().is_empty());
        let points = vec![0., 0., 10., 20.];
        let svg = renderer.export_svg(graph, points.clone()).unwrap();
        let view = [2., 4., 3., 9.];
        let offset = renderer
            .draw_view(graph, points.clone(), &[2], &view)
            .unwrap();
        assert_eq!(offset, renderer.draw.as_ptr() as usize);
        assert_eq!(&renderer.draw[..6], b"FLDG\x02\x00");
        assert_eq!(renderer.export_svg(graph, points.clone()).unwrap(), svg);
        assert_eq!(renderer.view_bounds(), view);
        renderer
            .draw_scaled(graph, points.clone(), &[2], &[], true, false, None)
            .unwrap();
        assert_eq!(renderer.view_bounds(), [0.5, 1.5, 19., 21.]);
        assert_eq!(renderer.export_svg(graph, points.clone()).unwrap(), svg);
        renderer.draw_lines(graph, points, &[2]).unwrap();
        assert_eq!(renderer.view_bounds(), [0., 10., -1., 21.]);
    }
}
