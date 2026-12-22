//! Compare requested parts of a session without copying its sample buffers.

use figlab_core::{
    data::{Array, Samples},
    shaped::Shape,
    store::{Metadata, Store, Variable},
};
use serde::{Deserialize, Deserializer, de};
use serde_json::Value;
use std::{collections::BTreeMap, fmt, marker::PhantomData};

pub(super) type Arrays = BTreeMap<String, Object<ExpectedArray>>;
pub(super) type Variables = BTreeMap<String, Object<ExpectedVariable>>;

// Serde normally accepts a list in field order as a struct. Test files
// require named fields even if every value in such a list would match.
#[derive(Debug)]
pub(super) struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<M: de::MapAccess<'de>>(self, fields: M) -> Result<Self::Value, M::Error> {
                T::deserialize(de::value::MapAccessDeserializer::new(fields)).map(Object)
            }
        }
        deserializer.deserialize_map(Fields(PhantomData))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Axis {
    start: Value,
    step: Value,
    unit: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExpectedArray {
    #[serde(rename = "type")]
    kind: String,
    #[serde(deserialize_with = "shape")]
    shape: Vec<usize>,
    coordinates: Vec<Option<Object<Axis>>>,
    unit: String,
    values: Vec<Value>,
}

fn shape<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<usize>, D::Error> {
    Vec::<Value>::deserialize(d)?
        .iter()
        .map(|v| {
            super::natural(v)
                .ok_or_else(|| de::Error::custom("expected a nonnegative integer dimension"))
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExpectedVariable {
    #[serde(rename = "type")]
    kind: String,
    value: Value,
}

// Only omission disables a check. Reject null and repeated paths.
pub(super) fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeMap<String, T>>, D::Error> {
    struct Paths<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Paths<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a map of absolute paths")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, mut entries: M) -> Result<Self::Value, M::Error> {
            let mut map = BTreeMap::new();
            while let Some((path, value)) = entries.next_entry::<String, T>()? {
                if map.insert(path.clone(), value).is_some() {
                    return Err(de::Error::custom(format!("duplicate path {path}")));
                }
            }
            Ok(map)
        }
    }
    deserializer.deserialize_map(Paths(PhantomData)).map(Some)
}

pub(super) fn check(
    store: &Store,
    mut arrays: Option<Arrays>,
    mut variables: Option<Variables>,
) -> Result<(), String> {
    if arrays.is_none() && variables.is_none() {
        return Ok(());
    }
    for (path, entry) in store.index().entries {
        match entry {
            Metadata::Array { .. } => {
                if let Some(expected) = &mut arrays {
                    let Object(want) = expected
                        .remove(&path)
                        .ok_or_else(|| format!("unexpected array {path}"))?;
                    let actual = store
                        .data(&path)
                        .map_err(|_| format!("missing array {path}"))?;
                    want.check(actual).map_err(|e| format!("{path}: {e}"))?;
                }
            }
            Metadata::Number | Metadata::Text => {
                if let Some(expected) = &mut variables {
                    let Object(want) = expected
                        .remove(&path)
                        .ok_or_else(|| format!("unexpected variable {path}"))?;
                    let actual = store
                        .variable(&path)
                        .map_err(|_| format!("missing variable {path}"))?;
                    let matches = match actual {
                        Variable::Number(n) => want.kind == "number" && float(&want.value, *n),
                        Variable::Text(s) => {
                            want.kind == "string" && want.value.as_str() == Some(s)
                        }
                    };
                    if !matches {
                        return Err(format!(
                            "{path}: expected {} {}, got {actual:?}",
                            want.kind, want.value
                        ));
                    }
                }
            }
            Metadata::Folder => {}
        }
    }
    if let Some((path, _)) = arrays.and_then(|mut map| map.pop_first()) {
        return Err(format!("missing array {path}"));
    }
    if let Some((path, _)) = variables.and_then(|mut map| map.pop_first()) {
        return Err(format!("missing variable {path}"));
    }
    Ok(())
}

fn float(want: &Value, actual: f64) -> bool {
    match want.as_str() {
        Some("nan") => actual.is_nan(),
        Some("inf") => actual == f64::INFINITY,
        Some("-inf") => actual == f64::NEG_INFINITY,
        _ => want
            .as_f64()
            .is_some_and(|n| n.to_bits() == actual.to_bits()),
    }
}

fn integer<T: fmt::Display>(want: &Value, actual: &T) -> bool {
    want.as_str().is_some_and(|s| s == actual.to_string())
}

impl ExpectedArray {
    fn check(&self, array: &Array) -> Result<(), String> {
        let shape = match array.shape() {
            Shape::Vector(n) => vec![n],
            Shape::Matrix { columns, rows } => vec![columns, rows],
        };
        if self.shape != shape {
            return Err(format!("expected shape {:?}, got {shape:?}", self.shape));
        }
        if self.unit != array.unit() {
            return Err(format!(
                "expected unit {:?}, got {:?}",
                self.unit,
                array.unit()
            ));
        }
        if self.coordinates.len() != shape.len() {
            return Err("expected one coordinate entry per dimension".into());
        }
        for (i, (want, actual)) in self.coordinates.iter().zip(array.coordinates()).enumerate() {
            let matches = match (want, actual) {
                (None, None) => true,
                (Some(Object(w)), Some(a)) => {
                    float(&w.start, a.start) && float(&w.step, a.step) && w.unit == a.unit
                }
                _ => false,
            };
            if !matches {
                return Err(format!("axis {}: expected {want:?}, got {actual:?}", i + 1));
            }
        }
        match array.samples() {
            Samples::Float64(v) => self.samples("float64", v, |w, a| float(w, *a)),
            Samples::DateTime(v) => self.samples("datetime", v, |w, a| float(w, *a)),
            Samples::Float32(v) => self.samples("float32", v, |w, a| match w.as_f64() {
                Some(n) => (n as f32).is_finite() && (n as f32).to_bits() == a.to_bits(),
                None => float(w, f64::from(*a)),
            }),
            Samples::Int8(v) => self.samples("int8", v, integer),
            Samples::Int16(v) => self.samples("int16", v, integer),
            Samples::Int32(v) => self.samples("int32", v, integer),
            Samples::Int64(v) => self.samples("int64", v, integer),
            Samples::Uint8(v) => self.samples("uint8", v, integer),
            Samples::Uint16(v) => self.samples("uint16", v, integer),
            Samples::Uint32(v) => self.samples("uint32", v, integer),
            Samples::Uint64(v) => self.samples("uint64", v, integer),
            Samples::Complex128(v) => self.samples("complex128", v, |w, a| {
                matches!(w.as_array().map(Vec::as_slice), Some([r, i]) if float(r, a[0]) && float(i, a[1]))
            }),
            Samples::Text(v) => self.samples("string", v, |w, a| match a {
                Some(s) => w.as_str() == Some(s),
                None => w.is_null(),
            }),
        }
    }

    fn samples<T: fmt::Debug>(
        &self,
        kind: &str,
        values: &[T],
        equal: impl Fn(&Value, &T) -> bool,
    ) -> Result<(), String> {
        if self.kind != kind {
            return Err(format!("expected type {:?}, got {kind}", self.kind));
        }
        if self.values.len() != values.len() {
            return Err(format!(
                "expected {} values, got {}",
                self.values.len(),
                values.len()
            ));
        }
        for (i, (want, actual)) in self.values.iter().zip(values).enumerate() {
            if !equal(want, actual) {
                return Err(format!("values[{i}]: expected {want}, got {actual:?}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
