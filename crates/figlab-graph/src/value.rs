//! Text values checked both in Rust constructors and when reading JSON.
use crate::GraphError;
use serde::{Deserialize, Serialize};

/// An opaque RGB line color. Graph JSON stores the value as `#rrggbb`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Color(pub [u8; 3]);

impl Color {
    /// Default for a line in the command language.
    pub const BLACK: Self = Self([0; 3]);

    /// Color at a zero-based position in the Quick Plot palette (spec.md 8.1).
    pub fn quick_plot(index: usize) -> Self {
        const PALETTE: [Color; 11] = [
            Color::BLACK,
            Color([0x1f, 0x77, 0xb4]),
            Color([0xff, 0x7f, 0x0e]),
            Color([0x2c, 0xa0, 0x2c]),
            Color([0xd6, 0x27, 0x28]),
            Color([0x94, 0x67, 0xbd]),
            Color([0x8c, 0x56, 0x4b]),
            Color([0xe3, 0x77, 0xc2]),
            Color([0x7f, 0x7f, 0x7f]),
            Color([0xbc, 0xbd, 0x22]),
            Color([0x17, 0xbe, 0xcf]),
        ];
        PALETTE[index % PALETTE.len()]
    }
}

impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let [r, g, b] = self.0;
        s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

impl TryFrom<String> for Color {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let invalid = "expected a color in #rrggbb form";
        let hex = text.strip_prefix('#').ok_or(invalid)?;
        if hex.len() != 6 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(invalid);
        }
        let rgb = u32::from_str_radix(hex, 16).map_err(|_| invalid)?;
        let [_, r, g, b] = rgb.to_be_bytes();
        Ok(Self([r, g, b]))
    }
}

fn valid_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= 255
        && bytes.next().is_some_and(|c| c.is_ascii_alphabetic())
        && bytes.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// An ID with the lexical form of a name (language.md 2.3).
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Name(String);

impl Name {
    /// Check the spelling of a graph or trace ID.
    pub fn new(text: &str) -> Result<Self, GraphError> {
        Self::try_from(text.to_owned())
    }

    /// Borrow the ID.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Name {
    type Error = GraphError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if valid_name(&text) {
            Ok(Self(text))
        } else {
            Err(GraphError::InvalidName(text))
        }
    }
}

/// An absolute path to an array or a fit result folder. Graphs own no samples.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ArrayPath(String);

impl ArrayPath {
    /// Borrow the full path, including `root.`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn leaf(&self) -> &str {
        self.0.rsplit('.').next().unwrap()
    }
}

impl TryFrom<String> for ArrayPath {
    type Error = GraphError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text
            .strip_prefix("root.")
            .is_some_and(|s| s.split('.').all(valid_name))
        {
            Ok(Self(text))
        } else {
            Err(GraphError::InvalidName(text))
        }
    }
}

/// A positive physical length. Keep the original spelling for storage.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Length {
    literal: String,
    pt: f64,
}

impl Serialize for Length {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.literal)
    }
}

impl Length {
    /// The length in points for layout and point selection.
    pub fn pt(&self) -> f64 {
        self.pt
    }
}

impl TryFrom<String> for Length {
    type Error = GraphError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(text, None)
    }
}

impl Length {
    pub(crate) fn parse(text: String, option: Option<&'static str>) -> Result<Self, GraphError> {
        let invalid = |literal| GraphError::InvalidLength { literal, option };
        let Some((number, unit)) = text.split_at_checked(text.len().saturating_sub(2)) else {
            return Err(invalid(text));
        };
        let scale = match unit {
            "mm" => 72.0 / 25.4,
            "cm" => 72.0 / 2.54,
            "pt" => 1.0,
            "in" => 72.0,
            _ => return Err(invalid(text)),
        };
        // Rust also parses forms the command language rejects, such as .5
        // and 1.e3. Check the mantissa boundaries before parsing.
        let mantissa = number.split(['e', 'E']).next().unwrap().as_bytes();
        if mantissa.first().is_some_and(u8::is_ascii_digit)
            && mantissa.last().is_some_and(u8::is_ascii_digit)
            && let Ok(value) = number.parse::<f64>()
        {
            let pt = value * scale;
            if pt.is_finite() && pt > 0.0 {
                return Ok(Self { literal: text, pt });
            }
        }
        Err(invalid(text))
    }
}
