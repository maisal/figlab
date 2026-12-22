//! Draw data shared by screen and export (spec.md 9.1).
//! See docs/draw-data.md for the format read by TypeScript.

use std::collections::BTreeMap;
use std::num::TryFromIntError;
use std::ops::Range;

mod figure;
pub use figure::{FIGURE_VERSION, Figure, PlotArea, Stroke, StrokeKind};

/// Version of the FLTX text section.
pub const TEXT_VERSION: u16 = 1;

/// The face that gives glyph IDs their meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Font {
    /// Bundled static Arimo Regular, without hinting.
    ArimoRegular = 0,
}

impl Font {
    /// The family name for editable SVG text.
    pub fn family(self) -> &'static str {
        match self {
            Self::ArimoRegular => "Arimo",
        }
    }
}

/// One positioned glyph. Several glyphs may cover the same cluster.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    /// ID in the run's font.
    pub id: u32,
    /// Half-open byte range in the original UTF-8 text.
    pub cluster: Range<u32>,
    /// Distance right of the run origin.
    pub x_pt: f64,
    /// Distance below the baseline.
    pub y_pt: f64,
}

/// Plain text shaped in one font and size.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    /// Font of every glyph in this run.
    pub font: Font,
    /// Size of one em in points.
    pub size_pt: f64,
    /// Baseline origin measured from the left edge.
    pub x_pt: f64,
    /// Baseline origin measured from the top edge.
    pub y_pt: f64,
    /// Clockwise rotation about the baseline origin.
    pub rotation_deg: f64,
    /// Total horizontal advance, including kerning.
    pub width_pt: f64,
    /// Distance above the baseline for layout.
    pub ascent_pt: f64,
    /// Distance below the baseline for layout.
    pub descent_pt: f64,
    /// Original text for export.
    pub text: String,
    /// Glyphs in drawing order.
    pub glyphs: Vec<Glyph>,
}

/// One path command in unscaled font units, with y increasing upwards.
#[derive(Debug, Clone, PartialEq)]
pub enum PathCommand {
    /// Start a contour at (x, y).
    Move([f32; 2]),
    /// Draw a line to (x, y).
    Line([f32; 2]),
    /// Quadratic control point and endpoint.
    Quad([f32; 4]),
    /// Two cubic control points and endpoint.
    Cubic([f32; 6]),
    /// Close the contour.
    Close,
}

/// The text section of one figure. Version 1 uses only Arimo Regular.
#[derive(Debug, Clone, PartialEq)]
pub struct TextData {
    /// Divide the font size by this value to get points per font unit.
    pub units_per_em: u16,
    /// One outline per distinct glyph ID, shared across runs and sizes.
    pub outlines: BTreeMap<u32, Vec<PathCommand>>,
    /// Labels in drawing order.
    pub runs: Vec<GlyphRun>,
}

impl TextData {
    /// Encode the text section for an unaligned little-endian DataView.
    pub fn encode(&self) -> Result<Vec<u8>, TryFromIntError> {
        let mut bytes = Vec::from(*b"FLTX");
        bytes.extend(TEXT_VERSION.to_le_bytes());
        bytes.extend(self.units_per_em.to_le_bytes());
        bytes.extend(u32::try_from(self.outlines.len())?.to_le_bytes());
        bytes.extend(u32::try_from(self.runs.len())?.to_le_bytes());
        for (id, commands) in &self.outlines {
            bytes.extend(id.to_le_bytes());
            bytes.extend(u32::try_from(commands.len())?.to_le_bytes());
            for command in commands {
                let (verb, coords): (u8, &[f32]) = match command {
                    PathCommand::Move(p) => (0, p),
                    PathCommand::Line(p) => (1, p),
                    PathCommand::Quad(p) => (2, p),
                    PathCommand::Cubic(p) => (3, p),
                    PathCommand::Close => (4, &[]),
                };
                bytes.push(verb);
                for coordinate in coords {
                    bytes.extend(coordinate.to_le_bytes());
                }
            }
        }
        for run in &self.runs {
            bytes.push(run.font as u8);
            for value in [
                run.size_pt,
                run.x_pt,
                run.y_pt,
                run.rotation_deg,
                run.width_pt,
                run.ascent_pt,
                run.descent_pt,
            ] {
                bytes.extend(value.to_le_bytes());
            }
            bytes.extend(u32::try_from(run.text.len())?.to_le_bytes());
            bytes.extend(run.text.as_bytes());
            bytes.extend(u32::try_from(run.glyphs.len())?.to_le_bytes());
            for glyph in &run.glyphs {
                bytes.extend(glyph.id.to_le_bytes());
                bytes.extend(glyph.cluster.start.to_le_bytes());
                bytes.extend(glyph.cluster.end.to_le_bytes());
                bytes.extend(glyph.x_pt.to_le_bytes());
                bytes.extend(glyph.y_pt.to_le_bytes());
            }
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_wire_layout_uses_utf8_and_unaligned_little_endian_fields() {
        let data = TextData {
            units_per_em: 2048,
            outlines: BTreeMap::from([(
                42,
                vec![PathCommand::Move([1.5, 2.0]), PathCommand::Close],
            )]),
            runs: vec![GlyphRun {
                font: Font::ArimoRegular,
                size_pt: 9.0,
                x_pt: 2.0,
                y_pt: 3.0,
                rotation_deg: -90.0,
                width_pt: 4.0,
                ascent_pt: 5.0,
                descent_pt: 6.0,
                text: "−".to_owned(),
                glyphs: vec![Glyph {
                    id: 42,
                    cluster: 0..3,
                    x_pt: 0.5,
                    y_pt: -1.0,
                }],
            }],
        };
        let bytes = data.encode().unwrap();
        assert_eq!(&bytes[0..16], b"FLTX\x01\0\0\x08\x01\0\0\0\x01\0\0\0");
        assert_eq!(&bytes[16..25], &[42, 0, 0, 0, 2, 0, 0, 0, 0]);
        assert_eq!(&bytes[25..29], &1.5_f32.to_le_bytes());
        assert_eq!(&bytes[29..33], &2.0_f32.to_le_bytes());
        assert_eq!(&bytes[33..35], &[4, 0]);
        for (i, value) in [9.0_f64, 2.0, 3.0, -90.0, 4.0, 5.0, 6.0].iter().enumerate() {
            assert_eq!(&bytes[35 + 8 * i..43 + 8 * i], &value.to_le_bytes());
        }
        assert_eq!(&bytes[91..95], &[3, 0, 0, 0]);
        assert_eq!(&bytes[95..98], "−".as_bytes());
        assert_eq!(
            &bytes[98..114],
            &[1, 0, 0, 0, 42, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0]
        );
        assert_eq!(&bytes[114..122], &0.5_f64.to_le_bytes());
        assert_eq!(&bytes[122..], &(-1.0_f64).to_le_bytes());
    }
}
