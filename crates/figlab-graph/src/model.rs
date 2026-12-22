//! JSON of a single stored graph (spec.md 8.1).

use crate::{ArrayPath, Color, GraphError, Length, Name};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::collections::BTreeSet;

// M2 has one supported choice for each of these settings. Keep the values
// explicit in storage. A later milestone can extend each setting separately.
macro_rules! fixed {
    ($name:ident, $value:literal) => {
        #[doc = concat!("The M2 setting `", $value, "`.")]
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name;

        impl $name {
            /// Text used in the graph JSON.
            pub fn as_str(self) -> &'static str {
                $value
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str($value)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                if String::deserialize(d)? == $value {
                    Ok(Self)
                } else {
                    Err(D::Error::custom(concat!("expected ", $value)))
                }
            }
        }
    };
}

fixed!(Auto, "auto");
fixed!(Arimo, "Arimo");
fixed!(Bottom, "bottom");
fixed!(Left, "left");
/// How to map samples onto an axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    /// Draw the input value.
    #[default]
    Linear,
    /// Draw its base-ten logarithm.
    Log,
}

/// Automatic limits or a fixed interval in plot coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AxisRange {
    /// Use the visible data.
    Automatic(Auto),
    /// Two finite, increasing limits. On log axes these are exponents.
    Fixed(#[serde(deserialize_with = "limits")] [f64; 2]),
}

impl Default for AxisRange {
    fn default() -> Self {
        Self::Automatic(Auto)
    }
}

fn limits<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 2], D::Error> {
    let [lo, hi] = <[f64; 2]>::deserialize(d)?;
    if lo.is_finite() && hi.is_finite() && lo < hi {
        Ok([lo, hi])
    } else {
        Err(D::Error::custom("expected finite increasing limits"))
    }
}

fixed!(Xy, "xy");
fixed!(Line, "line");
fixed!(Solid, "solid");

/// The physical plot rectangle, excluding labels and ticks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields, rename_all = "camelCase")]
pub struct Size {
    /// Width inside the axes.
    pub plot_width: Length,
    /// Height inside the axes.
    pub plot_height: Length,
    /// Margins come from the layout.
    pub margins: Auto,
}

/// Typeface and sizes shared by the screen and export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields, rename_all = "camelCase")]
pub struct Font {
    /// Family of the regular face.
    pub family: Arimo,
    /// Axis label size.
    pub size: Length,
    /// Tick label size.
    pub tick_size: Length,
}

/// An axis on one side of the plot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct Axis<P> {
    /// Side of the plot.
    pub position: P,
    /// How to map values to coordinates.
    pub scale: Scale,
    /// Limits saved with the graph.
    pub range: AxisRange,
    /// Axis label, initially empty.
    pub label: String,
}

/// Axis IDs match the references in the trace.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct Axes {
    /// Horizontal x axis.
    pub bottom: Axis<Bottom>,
    /// Vertical y axis.
    pub left: Axis<Left>,
    /// Unix second at x = 0 for calendar labels on the bottom axis.
    #[serde(
        default,
        rename = "xTimeOrigin",
        deserialize_with = "time_origin",
        skip_serializing_if = "Option::is_none"
    )]
    pub x_time_origin: Option<i64>,
}

// JSON Schema also accepts integer-valued JSON numbers written as 1.0.
fn time_origin<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    let seconds = f64::deserialize(d)?;
    if !(-62_135_596_800.0..=253_402_300_799.0).contains(&seconds) || seconds.trunc() != seconds {
        return Err(D::Error::custom(
            "expected a whole second in years 1 to 9999",
        ));
    }
    Ok(Some(seconds as i64))
}

impl Axes {
    /// The saved Quick Plot window. A pair of automatic ranges gives None.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        match (self.bottom.range, self.left.range) {
            (AxisRange::Fixed([x0, x1]), AxisRange::Fixed([y0, y1])) => Some([x0, x1, y0, y1]),
            _ => None,
        }
    }

    /// Log flags in x, y order.
    pub fn logs(&self) -> [bool; 2] {
        [
            self.bottom.scale == Scale::Log,
            self.left.scale == Scale::Log,
        ]
    }

    pub(crate) fn validate(self) -> Result<Self, &'static str> {
        if self.x_time_origin.is_some() && self.bottom.scale == Scale::Log {
            return Err("a calendar axis must be linear");
        }
        if matches!(self.bottom.range, AxisRange::Fixed(_))
            != matches!(self.left.range, AxisRange::Fixed(_))
        {
            return Err("set both Quick Plot ranges together");
        }
        Ok(self)
    }

    pub(crate) fn label_from(&mut self, trace: &Trace) {
        if self.bottom.label.is_empty() {
            self.bottom.label = trace.x.leaf().to_owned();
        }
        if self.left.label.is_empty() {
            self.left.label = trace.y.leaf().to_owned();
        }
    }
}

/// Appearance of an xy line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct Style {
    /// Line or marker mode.
    pub mode: Line,
    /// Stroke color.
    pub color: Color,
    /// Physical stroke width.
    pub width: Length,
    /// Dash pattern.
    pub dash: Solid,
}

/// An xy trace. Both paths are absolute so that changing the current
/// folder cannot change the figure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields, rename_all = "camelCase")]
pub struct Trace {
    /// ID within this graph.
    pub id: Name,
    /// Trace type.
    #[serde(rename = "type")]
    pub kind: Xy,
    /// Path of the x array.
    pub x: ArrayPath,
    /// Path of the y array.
    pub y: ArrayPath,
    /// Horizontal axis ID.
    pub x_axis: Bottom,
    /// Vertical axis ID.
    pub y_axis: Left,
    /// Include this trace in the figure unless explicitly hidden.
    #[serde(default = "shown", skip_serializing_if = "is_shown")]
    pub visible: bool,
    /// Line settings.
    pub style: Style,
}

fn shown() -> bool {
    true
}
fn is_shown(value: &bool) -> bool {
    *value
}

impl Trace {
    /// Make a solid black line with a 1 pt stroke.
    pub fn line(id: &str, x: &str, y: &str) -> Result<Self, GraphError> {
        Ok(Self {
            id: Name::new(id)?,
            kind: Xy,
            x: x.to_owned().try_into()?,
            y: y.to_owned().try_into()?,
            x_axis: Bottom,
            y_axis: Left,
            visible: true,
            style: Style {
                mode: Line,
                color: Color::BLACK,
                width: "1pt".to_owned().try_into()?,
                dash: Solid,
            },
        })
    }
}

/// Stored settings. Zoom and temporarily hidden traces belong to the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct Graph {
    /// Unique graph ID in the model.
    pub id: Name,
    /// Plot area and margins.
    pub size: Size,
    /// Font settings.
    pub font: Font,
    /// Axes and labels.
    pub axes: Axes,
    /// Traces in drawing order.
    #[serde(deserialize_with = "unique_ids")]
    pub(crate) traces: Vec<Trace>,
}

impl Graph {
    /// Make an empty plot with M2 defaults. Both dimensions are length literals.
    pub fn new(id: &str, width: &str, height: &str) -> Result<Self, GraphError> {
        Ok(Self {
            id: Name::new(id)?,
            size: Size {
                plot_width: Length::parse(width.to_owned(), Some("width"))?,
                plot_height: Length::parse(height.to_owned(), Some("height"))?,
                margins: Auto,
            },
            font: Font {
                family: Arimo,
                size: "9pt".to_owned().try_into()?,
                tick_size: "8pt".to_owned().try_into()?,
            },
            axes: Axes::default(),
            traces: Vec::new(),
        })
    }

    /// Keep only traces included in the stored figure.
    pub fn visible_only(&self) -> Self {
        let mut graph = self.clone();
        graph.traces.retain(|trace| trace.visible);
        graph
    }

    /// Borrow traces in drawing order.
    pub fn traces(&self) -> &[Trace] {
        &self.traces
    }
}

fn unique_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Trace>, D::Error> {
    let traces = Vec::<Trace>::deserialize(d)?;
    let mut ids = BTreeSet::new();
    for trace in &traces {
        if !ids.insert(&trace.id) {
            return Err(D::Error::custom(GraphError::Exists(trace.id.clone())));
        }
    }
    Ok(traces)
}
