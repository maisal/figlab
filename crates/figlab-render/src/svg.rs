use std::fmt::Write;

use figlab_draw::{Figure, GlyphRun, StrokeKind};

use crate::RenderError;

/// Write the prepared figure as a standalone SVG. One viewBox unit is one pt.
/// Labels keep their original text and the baseline and advance from layout.
pub fn svg(figure: &Figure) -> Result<String, RenderError> {
    let (w, h) = (figure.width_pt, figure.height_pt);
    if !positive(w) || !positive(h) {
        return Err(RenderError::InvalidGeometry);
    }
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}">
<rect width="100%" height="100%" fill="#ffffff"/>
<g fill="none" stroke="#000000" stroke-linecap="butt" stroke-linejoin="round">
"##
    );
    for stroke in &figure.strokes {
        let kind = match stroke.kind {
            StrokeKind::Axis => "axis",
            StrokeKind::Tick => "tick",
            StrokeKind::Trace => "trace",
        };
        let width = stroke.width_pt;
        if !positive(width) || stroke.points.is_empty() {
            return Err(RenderError::InvalidGeometry);
        }
        write!(out, r#"<path class="{kind}" "#).unwrap();
        // Black paths inherit the group stroke, including the M2 reference.
        if stroke.rgb != [0; 3] {
            let [r, g, b] = stroke.rgb;
            write!(out, r##"stroke="#{r:02x}{g:02x}{b:02x}" "##).unwrap();
        }
        write!(out, r#"stroke-width="{width}" d=""#).unwrap();
        for (i, &[x, y]) in stroke.points.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                return Err(RenderError::InvalidGeometry);
            }
            let command = if i == 0 { "M" } else { " L" };
            write!(out, "{command}{x} {y}").unwrap();
        }
        out.push_str("\"/>\n");
    }
    out.push_str("</g>\n");
    for run in &figure.text.runs {
        label(&mut out, run)?;
    }
    out.push_str("</svg>\n");
    Ok(out)
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn label(out: &mut String, run: &GlyphRun) -> Result<(), RenderError> {
    let (x, y, rotation) = (run.x_pt, run.y_pt, run.rotation_deg);
    let (size, width) = (run.size_pt, run.width_pt);
    if !positive(size) || width < 0.0 || ![x, y, rotation, width].into_iter().all(f64::is_finite) {
        return Err(RenderError::InvalidGeometry);
    }
    let family = run.font.family();
    write!(out, r#"<text x="{x}" y="{y}" font-family="{family}, Arial, sans-serif" font-size="{size}" xml:space="preserve""#).unwrap();
    if width > 0.0 {
        write!(
            out,
            r#" textLength="{width}" lengthAdjust="spacingAndGlyphs""#
        )
        .unwrap();
    }
    if rotation != 0.0 {
        write!(out, r#" transform="rotate({rotation} {x} {y})""#).unwrap();
    }
    out.push('>');
    for ch in run.text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\t' | '\n' => out.push(ch),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => return Err(RenderError::InvalidLabel),
            _ => out.push(ch),
        }
    }
    out.push_str("</text>\n");
    Ok(())
}
