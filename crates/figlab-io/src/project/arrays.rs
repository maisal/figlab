//! Array sidecars. Keep text nulls distinct from empty strings.

use super::{Folder, Stage, at, bad, invalid, json, read_json};
use crate::npy::project as npy;
use figlab_core::{
    array::Coordinates,
    data::{Array, Samples},
    shaped::Shape,
};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, DeserializeSeed, SeqAccess, Visitor},
};
use std::{
    borrow::Cow,
    fmt,
    io::{self, BufReader, Read},
};

pub(super) struct Number(pub f64);

impl Serialize for Number {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.is_finite() {
            s.serialize_f64(self.0)
        } else {
            // JSON numbers cannot represent infinities or NaN payloads.
            s.serialize_str(&format!("bits:{:016x}", self.0.to_bits()))
        }
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = serde_json::Value::deserialize(d)?;
        if let Some(value) = raw.as_f64() {
            return Ok(Self(value));
        }
        if let Some(bits) = raw.as_str().and_then(|v| v.strip_prefix("bits:"))
            && bits.len() == 16
            && bits.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(bits) = u64::from_str_radix(bits, 16)
            && !f64::from_bits(bits).is_finite()
        {
            return Ok(Self(f64::from_bits(bits)));
        }
        Err(de::Error::custom("expected a number or nonfinite bits"))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "lowercase")]
enum Axis {
    Linear {
        start: Number,
        step: Number,
        unit: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
enum Metadata<'a> {
    #[serde(rename = "array")]
    Array(Sidecar<'a>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar<'a> {
    #[serde(rename = "type")]
    element: String,
    shape: Vec<usize>,
    coordinates: Vec<Option<Axis>>,
    labels: Vec<Option<Cow<'a, [String]>>>,
    unit: Cow<'a, str>,
    note: Cow<'a, str>,
    preamble: Vec<Cow<'a, str>>,
}

fn metadata(base: &str, text: bool) -> String {
    if text {
        format!("{base}.meta.json")
    } else {
        format!("{base}.json")
    }
}

pub(super) fn write(stage: &mut impl Stage, base: &str, data: &Array) -> io::Result<bool> {
    let shape = match data.shape() {
        Shape::Vector(n) => vec![n],
        Shape::Matrix { columns, rows } => vec![columns, rows],
    };
    let coordinates = data
        .coordinates()
        .iter()
        .map(|c| {
            c.as_ref().map(|a| Axis::Linear {
                start: Number(a.start),
                step: Number(a.step),
                unit: a.unit.clone(),
            })
        })
        .collect();
    let mut notes = data.note_lines();
    let meta = Sidecar {
        element: npy::kind(data.samples()).into(),
        shape,
        coordinates,
        labels: data
            .labels()
            .iter()
            .map(|v| v.as_ref().map(|labels| Cow::Borrowed(labels.as_slice())))
            .collect(),
        unit: Cow::Borrowed(data.unit()),
        note: Cow::Borrowed(notes.next().unwrap_or_default()),
        preamble: notes.map(Cow::Borrowed).collect(),
    };
    let text = if let Samples::Text(strings) = data.samples() {
        stage.file(&format!("{base}.json"), &|out| {
            super::write_json(out, strings, text_limit(super::LIMIT))
        })?;
        true
    } else {
        stage.file(&format!("{base}.npy"), &|out| {
            npy::write(out, data.shape(), data.samples())
        })?;
        false
    };
    json(stage, &metadata(base, text), &Metadata::Array(meta))?;
    Ok(text)
}

// Each decoded byte needs at most six JSON bytes. The slot budget
// covers commas, indentation and quotes. An empty array needs three bytes.
fn text_limit(budget: usize) -> u64 {
    6 * budget as u64 + 3
}

// serde_json buffers each string before calling the visitor. Charge UTF-8
// bytes as they enter the decoder, so one oversized cell cannot use the
// budget reserved for other cells. Serde still validates all JSON syntax.
struct TextReader<R> {
    input: R,
    remaining: usize,
    state: StringState,
}

enum StringState {
    Outside,
    Inside,
    Escape,
    Hex(u16, u8),
}

impl<R: Read> Read for TextReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use StringState::*;
        let n = self.input.read(buf)?;
        for &b in &buf[..n] {
            let mut charge = 0;
            self.state = match (&self.state, b) {
                (Outside, b'"') => Inside,
                (Outside, _) => Outside,
                (Inside, b'"') => Outside,
                (Inside, b'\\') => Escape,
                (Escape, b'u') => Hex(0, 4),
                (Inside | Escape, _) => {
                    charge = 1;
                    Inside
                }
                (Hex(value, left), _) => {
                    let digit = char::from(b)
                        .to_digit(16)
                        .ok_or_else(|| invalid("bad Unicode escape"))?;
                    let value = value << 4 | digit as u16;
                    if *left == 1 {
                        // Each half of a surrogate pair pays two of its
                        // four bytes. Serde rejects unpaired surrogates.
                        charge = char::from_u32(value.into()).map_or(2, char::len_utf8);
                        Inside
                    } else {
                        Hex(value, left - 1)
                    }
                }
            };
            self.remaining = self
                .remaining
                .checked_sub(charge)
                .ok_or_else(|| invalid("text exceeds the memory budget"))?;
        }
        Ok(n)
    }
}

// Bound the slot count before reading strings, even for a malicious
// payload containing more items than the sidecar declares.
struct Text {
    count: usize,
    budget: usize,
}

impl<'de> Visitor<'de> for Text {
    type Value = Vec<Option<String>>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} strings or nulls", self.count)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let too_big = || de::Error::custom("text exceeds the memory budget");
        let mut space = self
            .budget
            .checked_sub(self.count.saturating_mul(24))
            .ok_or_else(too_big)?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(self.count)
            .map_err(|_| too_big())?;
        for i in 0..self.count {
            let value: Option<String> = seq
                .next_element()?
                .ok_or_else(|| de::Error::invalid_length(i, &self))?;
            if let Some(s) = &value {
                space = space.checked_sub(s.capacity()).ok_or_else(too_big)?;
            }
            values.push(value);
        }
        if seq.next_element::<de::IgnoredAny>()?.is_some() {
            return Err(de::Error::invalid_length(self.count + 1, &self));
        }
        Ok(values)
    }
}

impl<'de> DeserializeSeed<'de> for Text {
    type Value = Vec<Option<String>>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_seq(self)
    }
}

pub(super) fn read(
    folder: &impl Folder,
    base: &str,
    text: bool,
    budget: usize,
) -> io::Result<Array> {
    let Metadata::Array(meta) = read_json(folder, &metadata(base, text), super::LIMIT)?;
    let shape = match *meta.shape.as_slice() {
        [n] => Shape::Vector(n),
        [columns, rows] => Shape::Matrix { columns, rows },
        _ => return Err(invalid("an array needs one or two dimensions")),
    };
    let count = shape.point_count().map_err(bad)?;
    if meta.coordinates.len() != shape.dimensions()
        || meta.labels.len() != shape.dimensions()
        || text != (meta.element == "string")
    {
        return Err(invalid("invalid array sidecar"));
    }
    let samples = if text {
        let path = format!("{base}.json");
        let (size, input) = folder.file(&path)?;
        if count > budget / 24 || size < (count as u64 * 3 + 1).max(2) || size > text_limit(budget)
        {
            return Err(invalid(
                "text payload size does not fit the shape or budget",
            ));
        }
        let bounded = TextReader {
            input,
            remaining: budget - count * 24,
            state: StringState::Outside,
        };
        let mut decoder = serde_json::Deserializer::from_reader(BufReader::new(bounded));
        let strings = Text { count, budget }
            .deserialize(&mut decoder)
            .map_err(|e| at(&path, invalid(e.to_string())))?;
        decoder.end()?;
        Samples::Text(strings)
    } else {
        let path = format!("{base}.npy");
        let (size, input) = folder.file(&path)?;
        npy::read(input, size, shape, &meta.element, budget).map_err(|e| at(&path, e))?
    };
    let mut result = Array::new(shape, samples).map_err(bad)?;
    for (i, axis) in meta.coordinates.into_iter().enumerate() {
        result
            .set_coordinates(
                i,
                axis.map(|Axis::Linear { start, step, unit }| Coordinates {
                    start: start.0,
                    step: step.0,
                    unit,
                }),
            )
            .map_err(bad)?;
    }
    for (i, labels) in meta.labels.into_iter().enumerate() {
        result
            .set_labels(i, labels.map(Cow::into_owned))
            .map_err(bad)?;
    }
    result.set_unit(meta.unit.into_owned());
    result.set_note(
        meta.note.into_owned(),
        meta.preamble.into_iter().map(Cow::into_owned).collect(),
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_text_and_surrogate_pairs_use_decoded_size() {
        let json = br#"[null,"a\u0000\u00c5\u20ac\ud83d\ude00\n\"\\"]"#;
        let text = "a\0Å€\u{1f600}\n\"\\";
        let mut reader = TextReader {
            input: json.as_slice(),
            remaining: text.len(),
            state: StringState::Outside,
        };
        // Exercise boundaries inside the escapes.
        let decoder = BufReader::with_capacity(1, &mut reader);
        let result: Vec<Option<String>> = serde_json::from_reader(decoder).unwrap();
        assert_eq!(result, [None, Some(text.into())]);
        assert_eq!(reader.remaining, 0);
    }

    #[test]
    fn reject_a_cell_before_reading_the_whole_string() {
        let mut reader = TextReader {
            input: br#"["abc","abcdefghijklmnopqrstuv"]"#.as_slice(),
            remaining: 4,
            state: StringState::Outside,
        };
        let source = BufReader::with_capacity(1, &mut reader);
        let mut decoder = serde_json::Deserializer::from_reader(source);
        let err = Text {
            count: 2,
            budget: 2 * 24 + 4,
        }
        .deserialize(&mut decoder)
        .unwrap_err();
        assert!(err.to_string().contains("text exceeds the memory budget"));
        // Leave room for the decoder to look ahead after the error.
        assert!(reader.input.len() >= 12);
    }
}
