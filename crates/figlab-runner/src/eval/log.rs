//! Stream expression output to the host without allocating a second array.

use super::Value;
use figlab_core::{data::Samples, shaped::Shape};
use std::fmt;

fn number(f: &mut fmt::Formatter<'_>, value: f64) -> fmt::Result {
    if value.is_nan() {
        f.write_str("nan")
    } else {
        write!(f, "{value}")
    }
}

fn string(f: &mut fmt::Formatter<'_>, value: &str) -> fmt::Result {
    f.write_str("\"")?;
    for part in value.split_inclusive('"') {
        f.write_str(part)?;
        if part.ends_with('"') {
            f.write_str("\"")?;
        }
    }
    f.write_str("\"")
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let array = match self {
            Self::Number(n) => return number(f, *n),
            Self::Text(s) => return string(f, s),
            Self::Array(a) => a,
        };
        let columns = match array.shape() {
            Shape::Vector(n) => n,
            Shape::Matrix { columns, .. } => columns,
        };
        f.write_str("[")?;
        for i in 0..array.shape().point_count().expect("validated shape") {
            if i > 0 {
                f.write_str(if i % columns == 0 { "; " } else { ", " })?;
            }
            match array.samples() {
                Samples::Float64(v) | Samples::DateTime(v) => number(f, v[i])?,
                Samples::Float32(v) => number(f, v[i].into())?,
                Samples::Int8(v) => write!(f, "{}", v[i])?,
                Samples::Int16(v) => write!(f, "{}", v[i])?,
                Samples::Int32(v) => write!(f, "{}", v[i])?,
                Samples::Int64(v) => write!(f, "{}", v[i])?,
                Samples::Uint8(v) => write!(f, "{}", v[i])?,
                Samples::Uint16(v) => write!(f, "{}", v[i])?,
                Samples::Uint32(v) => write!(f, "{}", v[i])?,
                Samples::Uint64(v) => write!(f, "{}", v[i])?,
                Samples::Text(v) => match &v[i] {
                    Some(s) => string(f, s)?,
                    None => f.write_str("null")?,
                },
                Samples::Complex128(v) => {
                    f.write_str("(")?;
                    number(f, v[i][0])?;
                    f.write_str(", ")?;
                    number(f, v[i][1])?;
                    f.write_str(")")?;
                }
            }
        }
        f.write_str("]")
    }
}
