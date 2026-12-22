use std::num::TryFromIntError;

use crate::TextData;

/// Version of the FLDG figure format.
pub const FIGURE_VERSION: u16 = 2;

/// Interior of a graph, excluding labels and margins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlotArea {
    /// Distance from the left of the page.
    pub x_pt: f64,
    /// Distance from the top of the page.
    pub y_pt: f64,
    /// Width in points.
    pub width_pt: f64,
    /// Height in points.
    pub height_pt: f64,
}

/// The role of a stroke in the graph layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StrokeKind {
    /// An axis line.
    Axis = 0,
    /// One tick mark.
    Tick = 1,
    /// One continuous part of a line trace.
    Trace = 2,
}

/// A solid polyline with round joins and butt caps.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Element to draw.
    pub kind: StrokeKind,
    /// Opaque red, green and blue channels, in that order.
    pub rgb: [u8; 3],
    /// Line width in points.
    pub width_pt: f64,
    /// Page positions in points from the top left, with y increasing downwards.
    pub points: Vec<[f64; 2]>,
}

/// A page of draw data. Paint the strokes in order, then the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    /// Full width in points, including margins.
    pub width_pt: f64,
    /// Full height in points, including margins.
    pub height_pt: f64,
    /// Area available for the series.
    pub plot: PlotArea,
    /// Axis lines, ticks and traces.
    pub strokes: Vec<Stroke>,
    /// Positioned labels and their outlines.
    pub text: TextData,
}

impl Figure {
    /// Encode one figure for the DataView described in docs/draw-data.md.
    pub fn encode(&self) -> Result<Vec<u8>, TryFromIntError> {
        let mut bytes = Vec::from(*b"FLDG");
        bytes.extend(FIGURE_VERSION.to_le_bytes());
        for value in [
            self.width_pt,
            self.height_pt,
            self.plot.x_pt,
            self.plot.y_pt,
            self.plot.width_pt,
            self.plot.height_pt,
        ] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(u32::try_from(self.strokes.len())?.to_le_bytes());
        for stroke in &self.strokes {
            bytes.push(stroke.kind as u8);
            bytes.extend(stroke.rgb);
            bytes.extend(stroke.width_pt.to_le_bytes());
            bytes.extend(u32::try_from(stroke.points.len())?.to_le_bytes());
            for point in &stroke.points {
                for coordinate in point {
                    bytes.extend(coordinate.to_le_bytes());
                }
            }
        }
        bytes.extend(self.text.encode()?);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figure_wire_format_is_unaligned_and_ends_with_a_text_section() {
        let figure = Figure {
            width_pt: 100.0,
            height_pt: 80.0,
            plot: PlotArea {
                x_pt: 11.0,
                y_pt: 3.0,
                width_pt: 86.0,
                height_pt: 67.0,
            },
            strokes: vec![Stroke {
                kind: StrokeKind::Trace,
                rgb: [31, 119, 180],
                width_pt: 1.0,
                points: vec![[11.0, 60.0], [77.5, 22.0]],
            }],
            text: TextData {
                units_per_em: 2048,
                outlines: Default::default(),
                runs: Vec::new(),
            },
        };
        let bytes = figure.encode().unwrap();
        assert_eq!(&bytes[..6], b"FLDG\x02\x00");
        let numbers = |start, values: &[f64]| {
            for (i, v) in values.iter().enumerate() {
                let offset = start + 8 * i;
                assert_eq!(&bytes[offset..offset + 8], &v.to_le_bytes());
            }
        };
        numbers(6, &[100.0, 80.0, 11.0, 3.0, 86.0, 67.0]);
        assert_eq!(&bytes[54..62], &[1, 0, 0, 0, 2, 31, 119, 180]);
        numbers(62, &[1.0]);
        assert_eq!(&bytes[70..74], &[2, 0, 0, 0]);
        numbers(74, &[11.0, 60.0, 77.5, 22.0]);
        assert_eq!(&bytes[106..], &figure.text.encode().unwrap());
        assert_eq!([StrokeKind::Axis as u8, StrokeKind::Tick as u8], [0, 1]);
    }
}
