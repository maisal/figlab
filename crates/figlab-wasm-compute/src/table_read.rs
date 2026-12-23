//! Read project arrays without moving the full columns out of the worker.
use super::{Buffer, IMPORT_LIMIT, Samples, extreme, file_error, name_error};
use figlab_core::{data::Array, shaped::Shape, store::Metadata};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

const TEXT_LIMIT: usize = 8 * 1024 * 1024;
const INVALID: &str = "Invalid table range";

/// A matrix takes one entry even if it has millions of columns.
fn describe(path: &str, array: &Array, folder: &str, refresh: bool) -> Value {
    let kind = match array.samples() {
        Buffer::Text(_) => "string",
        Buffer::DateTime(_) => "datetime",
        _ => "number",
    };
    let displayed = path
        .rsplit_once('.')
        .is_some_and(|(parent, _)| parent == folder);
    let mut info = json!({"path":path, "type":kind, "unit":array.unit(), "displayed":displayed});
    let axes = array.coordinates();
    let (rows, axis) = match array.shape() {
        Shape::Vector(rows) => (rows, 0),
        Shape::Matrix { columns, rows } => {
            info["width"] = json!(columns);
            if let Some(x) = &axes[0]
                && x.start.is_finite()
                && x.step.is_finite()
            {
                info["x"] = json!({"start":x.start, "step":x.step, "unit":x.unit});
            }
            (rows, 1)
        }
    };
    info["count"] = json!(rows);
    info["coordinates"] = json!(axes[axis].is_some());
    if let Some(coord) = &axes[axis] {
        info["coordinateUnit"] = json!(coord.unit);
    }
    // Quick Plot uses vector summaries. Scrolling and opening the table
    // only need the layout and must not rescan the samples.
    let summarize = refresh && axis == 0;
    match array.samples() {
        Buffer::Text(values) => {
            if summarize {
                info["missing"] = json!(values.iter().filter(|s| s.is_none()).count());
            }
        }
        Buffer::Float64(values) | Buffer::DateTime(values) => {
            if summarize {
                summarize_numbers(&mut info, values, kind == "datetime");
            }
        }
        Buffer::Complex128(_) => info["readOnly"] = json!(true),
        Buffer::Float32(_) => {}
        _ => info["integer"] = json!(true),
    }
    info
}

fn summarize_numbers(info: &mut Value, values: &[f64], date: bool) {
    let mut missing = 0;
    let mut first = None;
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &value in values {
        if value.is_nan() {
            missing += 1;
            continue;
        }
        if first.is_none() && value.is_finite() {
            first = Some(value);
        }
        min = min.min(value);
        max = max.max(value);
    }
    info["missing"] = json!(missing);
    info["hasFinite"] = json!(first.is_some());
    info["min"] = if min <= max {
        extreme(min)
    } else {
        Value::Null
    };
    info["max"] = if min <= max {
        extreme(max)
    } else {
        Value::Null
    };
    if date && let Some(origin) = first {
        info["origin"] = json!(origin);
    }
}

#[wasm_bindgen]
impl Samples {
    /// Describe the arrays by absolute path. Refresh Quick Plot statistics
    /// after edits only.
    pub fn table_arrays(
        &self,
        refresh: Option<bool>,
        budget: Option<usize>,
    ) -> Result<String, JsError> {
        self.table_index(
            refresh == Some(true),
            IMPORT_LIMIT.min(budget.unwrap_or(IMPORT_LIMIT)),
        )
    }
}

impl Samples {
    pub(super) fn table_index(&self, refresh: bool, limit: usize) -> Result<String, JsError> {
        let store = &self.project.store;
        #[cfg(feature = "projects")]
        let folder = &self.table_folder;
        #[cfg(not(feature = "projects"))]
        let folder = store.current_folder();
        let mut budget = limit.saturating_sub(self.stored_bytes());
        let mut data = vec![b'['];
        for (path, meta) in store.index().entries {
            if !matches!(meta, Metadata::Array { .. }) {
                continue;
            }
            let array = store.data(&path).map_err(name_error)?;
            // Allow for escaped units and the copies at the wasm boundary.
            let cost = array
                .coordinates()
                .iter()
                .flatten()
                .fold(
                    path.len().saturating_add(array.unit().len()),
                    |bytes, axis| bytes.saturating_add(axis.unit.len()),
                )
                .saturating_mul(32)
                .saturating_add(4096);
            budget = budget
                .checked_sub(cost)
                .ok_or_else(|| file_error(&self.file, "table index exceeds the memory budget"))?;
            if data.len() > 1 {
                data.push(b',');
            }
            serde_json::to_writer(&mut data, &describe(&path, array, folder, refresh))?;
        }
        data.push(b']');
        Ok(String::from_utf8(data)?)
    }
}

#[wasm_bindgen]
impl Samples {
    /// Return a bounded window in column order. A shorter array ends at
    /// its last row. An empty cell within that array still occupies a slot.
    pub fn table_cells(
        &self,
        columns: &str,
        start: usize,
        count: usize,
    ) -> Result<Vec<u8>, JsError> {
        let columns: Vec<Value> = serde_json::from_str(columns)?;
        let end = range_end(start, count, columns.len()).ok_or_else(|| JsError::new(INVALID))?;
        let mut data = vec![b'['];
        let mut remaining = TEXT_LIMIT;
        for (i, column) in columns.iter().enumerate() {
            let path = column["path"]
                .as_str()
                .filter(|s| s.starts_with("root."))
                .ok_or_else(|| JsError::new(INVALID))?;
            let array = self.project.store.data(path).map_err(name_error)?;
            if i != 0 {
                data.push(b',');
            }
            write_column(&mut data, &mut remaining, array, column, start..end)
                .map_err(|reason| file_error(&self.file, reason))?;
        }
        data.push(b']');
        Ok(data)
    }
}

fn range_end(start: usize, count: usize, columns: usize) -> Option<usize> {
    if !(1..=256).contains(&count) || !(1..=64).contains(&columns) {
        return None;
    }
    Shape::Vector(start.checked_add(count)?).point_count().ok()
}

fn write_column(
    data: &mut Vec<u8>,
    remaining: &mut usize,
    array: &Array,
    column: &Value,
    range: std::ops::Range<usize>,
) -> Result<(), &'static str> {
    let coordinate = match column.get("coordinate") {
        None => false,
        Some(flag) => flag.as_bool().ok_or(INVALID)?,
    };
    let index = column.get("index");
    let (rows, width, axis) = match array.shape() {
        Shape::Vector(rows) => (rows, 1, 0),
        Shape::Matrix { rows, columns } => (rows, columns, 1),
    };
    let offset = if axis == 1 && !coordinate {
        index
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&i| i < width)
            .ok_or(INVALID)?
    } else if index.is_some() {
        return Err(INVALID);
    } else {
        0
    };
    let coords = if coordinate {
        Some(array.coordinates()[axis].as_ref().ok_or(INVALID)?)
    } else {
        None
    };
    data.push(b'[');
    for row in range.start..rows.min(range.end) {
        if row > range.start {
            data.push(b',');
        }
        if let Some(axis) = coords {
            let value = if row == 0 {
                axis.start
            } else {
                axis.start + row as f64 * axis.step
            };
            serde_json::to_writer(&mut *data, &number(value)).map_err(|_| INVALID)?;
        } else {
            let i = row * width + offset;
            if let Buffer::Text(values) = array.samples() {
                let cell = &values[i];
                *remaining = remaining
                    .checked_sub(cell.as_ref().map_or(0, String::len))
                    .ok_or("visible text exceeds the 8 MiB table limit")?;
                serde_json::to_writer(&mut *data, cell).map_err(|_| INVALID)?;
            } else {
                serde_json::to_writer(&mut *data, &sample(array.samples(), i))
                    .map_err(|_| INVALID)?;
            }
        }
    }
    data.push(b']');
    Ok(())
}

fn number(n: f64) -> Value {
    if n.is_nan() { Value::Null } else { extreme(n) }
}

fn sample(values: &Buffer, i: usize) -> Value {
    match values {
        Buffer::Float64(v) | Buffer::DateTime(v) => number(v[i]),
        Buffer::Float32(v) => number(f64::from(v[i])),
        Buffer::Int8(v) => json!(v[i]),
        Buffer::Int16(v) => json!(v[i]),
        Buffer::Int32(v) => json!(v[i]),
        Buffer::Uint8(v) => json!(v[i]),
        Buffer::Uint16(v) => json!(v[i]),
        Buffer::Uint32(v) => json!(v[i]),
        // JSON numbers would round these cells when JavaScript reads them.
        Buffer::Int64(v) => Value::String(v[i].to_string()),
        Buffer::Uint64(v) => Value::String(v[i].to_string()),
        Buffer::Complex128(v) => Value::String(format!("{:?}", v[i])),
        Buffer::Text(_) => unreachable!("text is written directly"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_core::array::Coordinates;
    use std::ops::Range;

    fn cells(array: &Array, column: Value, rows: Range<usize>) -> Value {
        let mut data = Vec::new();
        let mut budget = TEXT_LIMIT;
        write_column(&mut data, &mut budget, array, &column, rows).unwrap();
        serde_json::from_slice(&data).unwrap()
    }

    #[test]
    fn strided_columns_keep_wide_integers_and_use_the_second_axis_for_rows() {
        let mut matrix = Array::new(
            Shape::Matrix {
                columns: 2,
                rows: 3,
            },
            Buffer::Uint64(vec![0, 1, 2, u64::MAX, 4, 5]),
        )
        .unwrap();
        for (axis, start, step) in [(0, 2., 1.), (1, 8., -0.5)] {
            matrix
                .set_coordinates(
                    axis,
                    Some(Coordinates {
                        start,
                        step,
                        unit: "s".into(),
                    }),
                )
                .unwrap();
        }
        let info = describe("root.a.m", &matrix, "root.a", false);
        assert_eq!(info["width"], 2);
        assert_eq!(info["count"], 3);
        assert_eq!(info["x"]["start"], 2.);
        assert_eq!(info["displayed"], true);
        assert_eq!(info["integer"], true);
        assert_eq!(
            cells(&matrix, json!({"index":1}), 1..5),
            json!(["18446744073709551615", "5"])
        );
        assert_eq!(
            cells(&matrix, json!({"coordinate":true}), 0..5),
            json!([8., 7.5, 7.])
        );
        assert_eq!(cells(&matrix, json!({"index":0}), 4..5), json!([]));
        for invalid in [
            json!({}),
            json!({"index":2}),
            json!({"index":-1}),
            json!({"index":0.5}),
            json!({"index":1, "coordinate":true}),
        ] {
            let mut budget = TEXT_LIMIT;
            assert!(write_column(&mut Vec::new(), &mut budget, &matrix, &invalid, 0..1).is_err());
        }
    }

    #[test]
    fn refresh_after_edits_keeps_missing_dates_and_the_first_finite_origin() {
        let dates = Array::new(
            Shape::Vector(5),
            Buffer::DateTime(vec![f64::NAN, f64::INFINITY, -0., 5., f64::NEG_INFINITY]),
        )
        .unwrap();
        let info = describe("root.d", &dates, "root.a", true);
        assert_eq!(info["displayed"], false);
        assert_eq!(info["missing"], 1);
        assert_eq!(info["min"], "-inf");
        assert_eq!(info["max"], "inf");
        assert_eq!(info["hasFinite"], true);
        assert!(info["origin"].as_f64().unwrap().is_sign_negative());
        assert!(
            describe("root.d", &dates, "root", false)
                .get("missing")
                .is_none()
        );
        let page = cells(&dates, json!({}), 0..6);
        assert_eq!(page, json!([null, "inf", -0., 5., "-inf"]));
        assert!(page[2].as_f64().unwrap().is_sign_negative());
    }

    #[test]
    fn check_limits_and_share_the_text_budget_across_columns() {
        assert_eq!(range_end(1, 256, 64), Some(257));
        for (row, count, columns) in [
            (0, 0, 1),
            (0, 1, 0),
            (0, 1, 65),
            (0, 257, 1),
            (usize::MAX, 1, 1),
        ] {
            assert_eq!(range_end(row, count, columns), None);
        }
        let texts = Array::new(
            Shape::Vector(3),
            Buffer::Text(vec![None, Some(String::new()), Some("Å".into())]),
        )
        .unwrap();
        let mut budget = 3;
        let mut data = Vec::new();
        write_column(&mut data, &mut budget, &texts, &json!({}), 0..5).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&data).unwrap(),
            json!([null, "", "Å"])
        );
        assert_eq!(budget, 1);
        assert!(write_column(&mut data, &mut budget, &texts, &json!({}), 2..3).is_err());
        assert!(
            write_column(
                &mut data,
                &mut budget,
                &texts,
                &json!({"coordinate":true}),
                0..1
            )
            .is_err()
        );
    }
}
