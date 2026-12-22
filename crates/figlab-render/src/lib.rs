//! Layout, text measurement, draw data and SVG export (spec.md 9.1).

mod axis;
mod bars;
mod calendar;
mod clip;
mod fit;
mod layout;
mod svg;
mod text;

pub use fit::draw_fit;
pub use layout::{layout, layout_defined, layout_scaled, layout_view};
pub use svg::svg;
pub use text::{TextError, TextShaper};

/// A failure while preparing a figure or writing SVG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderError {
    /// Each graph trace needs exactly one array of prepared points.
    TraceCount,
    /// A view needs two finite, increasing ranges.
    InvalidView,
    /// E5010. A numeric operation on category labels.
    CategoryAxis(&'static str),
    /// No usable pairs remain for automatic logarithmic ranges.
    NoLogData,
    /// A coordinate or size cannot be represented in points.
    InvalidGeometry,
    /// A label contains a character forbidden in XML 1.0.
    InvalidLabel,
    /// A font or shaping error.
    Text(TextError),
}

impl From<TextError> for RenderError {
    fn from(value: TextError) -> Self {
        Self::Text(value)
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CategoryAxis(op) => write!(f, "E5010: {op} is not possible on a category axis"),
            Self::TraceCount => f.write_str("expected one point array per trace"),
            Self::InvalidView => f.write_str("expected two finite, increasing view ranges"),
            Self::NoLogData => f.write_str("log scale needs positive data on each log axis"),
            Self::InvalidGeometry => f.write_str("invalid figure geometry"),
            Self::InvalidLabel => f.write_str("invalid XML character in label"),
            Self::Text(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for RenderError {}
