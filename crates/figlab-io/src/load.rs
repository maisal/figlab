//! Build imported arrays privately. The runner commits the complete load.

use crate::{
    FileMetadata, ImportError, column_names,
    detect::{self, ColumnData, Overrides, Settings, Table},
    names::check_names,
    npy,
};
use figlab_core::{
    data::{Array, Samples},
    shaped::Shape,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// Format requested by the command. If omitted, use the file extension.
#[derive(Debug, PartialEq, Eq)]
pub enum Format {
    /// A delimited text table.
    Csv,
    /// A NumPy array with its own type and dimensions.
    Npy,
}

/// Import settings that apply to each matching file.
#[derive(Debug, Default)]
pub struct Options {
    /// Explicit input format, if supplied.
    pub format: Option<Format>,
    /// Combine text columns into one array.
    pub matrix: bool,
    /// Table settings. Leave names in the separate field for matrices.
    pub text: Overrides,
    /// Explicit array names in source order.
    pub names: Option<Vec<String>>,
}

fn invalid(file: &str, reason: impl ToString) -> ImportError {
    ImportError::File {
        file: file.into(),
        reason: reason.to_string(),
    }
}

/// Settings stored in the note and displayed by Quick Plot.
pub fn settings(s: &Settings, options: &Overrides) -> Value {
    let mut settings = json!({
        "encoding": s.encoding.as_str(), "bom": s.bom, "sep": s.sep.as_str(),
        "decimal": s.decimal.as_str(), "skip": s.skip, "header": s.header, "comment": s.comment,
    });
    if let Some(markers) = &options.missing {
        settings["missing"] = json!(markers);
    }
    settings
}

/// Keep the same original label, absolute time origin and preamble when
/// Quick Plot records a load and when the command is replayed.
pub fn column(
    meta: FileMetadata<'_>,
    settings: &Value,
    preamble: &Arc<[String]>,
    rows: usize,
    label: Option<String>,
    unit: Option<String>,
    data: Samples,
) -> Result<Array, ImportError> {
    let (unit, origin) = match &data {
        Samples::DateTime(values) => ("s".into(), values.iter().copied().find(|v| v.is_finite())),
        _ => (unit.unwrap_or_default(), None),
    };
    let mut array = Array::new(Shape::Vector(rows), data)
        .map_err(|_| invalid(meta.name, "invalid column size"))?;
    array.set_unit(unit);
    array.set_note(
        json!({
            "file": meta.name, "modified_ms": meta.modified_ms, "settings": settings,
            "label": label, "origin": origin
        })
        .to_string(),
        Arc::clone(preamble),
    );
    Ok(array)
}

impl Options {
    fn npy(&self, file: &str) -> bool {
        match self.format {
            Some(Format::Npy) => true,
            Some(Format::Csv) => false,
            None => file.to_ascii_lowercase().ends_with(".npy"),
        }
    }

    /// Reject oversized files before the host allocates the input buffer.
    /// NumPy keeps two payload buffers. Exclude at most 10,012 header
    /// bytes from each. Text reserves three input lengths for decoding.
    pub fn input_limit(&self, file: &str, budget: usize) -> usize {
        if self.npy(file) {
            budget.min(budget.saturating_add(2 * 10_012) / 3)
        } else {
            budget / 4
        }
    }

    /// Decode one file. The budget covers input bytes, decoded values,
    /// temporary buffers and the repeated settings in the column notes.
    pub fn read(
        &self,
        input: &[u8],
        meta: FileMetadata<'_>,
        stem: &str,
        budget: usize,
    ) -> Result<Vec<(String, Array)>, ImportError> {
        let file = meta.name;
        let large = || invalid(file, "import exceeds the memory budget");
        let available = budget
            .min(2_000_000_000)
            .checked_sub(input.len())
            .and_then(|left| left.checked_sub(file.len().saturating_mul(12).saturating_add(4096)))
            .ok_or_else(large)?;
        if self.npy(file) {
            if self.text != Overrides::default() {
                return Err(invalid(file, "text settings do not apply to NumPy files"));
            }
            // Keep the typed result and normalized bytes in memory together.
            let decoded = npy::read(input, input.len() as u64, available / 2)
                .map_err(|e| invalid(file, e))?;
            let shape = match decoded.shape {
                npy::Shape::Vector(n) => Shape::Vector(n),
                npy::Shape::Matrix { rows, columns } => Shape::Matrix { rows, columns },
            };
            let mut array =
                Array::new(shape, decoded.into_samples().map_err(|e| invalid(file, e))?)
                    .map_err(|_| invalid(file, "invalid array dimensions"))?;
            array.set_note(
                json!({
                    "file": file, "modified_ms": meta.modified_ms, "settings": {"format": "npy"}
                })
                .to_string(),
                Arc::default(),
            );
            return Ok(vec![(self.single_name(file, stem)?, array)]);
        }
        let table = match detect::detect_with_budget(input, file, &self.text, budget) {
            Ok(table) => table,
            // Automatic detection needs two columns. M2 also accepts a
            // one-column numeric CSV, including a quoted empty field.
            Err(_)
                if !self.matrix
                    && self.names.is_none()
                    && !input.contains(&b',')
                    && (self.text == Overrides::default()
                        || self.text
                            == Overrides {
                                header: Some(1),
                                ..Overrides::default()
                            })
                    && input.len().saturating_mul(16) <= available =>
            {
                use figlab_core::store::{OnConflict, Store};
                let mut store = Store::default();
                let result = crate::import_csv(&mut store, input, meta, OnConflict::Reject)?;
                let name = result.columns.into_iter().next().unwrap();
                let array = store.data(&name).map_err(ImportError::Name)?.clone();
                return Ok(vec![(name, array)]);
            }
            Err(error) => return Err(error),
        };
        let settings = settings(&table.settings, &self.text);
        let per_column = file
            .len()
            .saturating_mul(6)
            .saturating_add(settings.to_string().len())
            .saturating_add(4096);
        let cell = if self.matrix { 48 } else { 24 };
        let cost = table
            .columns
            .len()
            .saturating_mul(table.rows.saturating_mul(cell).saturating_add(per_column))
            .saturating_add(input.len().saturating_mul(3))
            .saturating_add(table.metadata.len().saturating_mul(24));
        if cost > available {
            return Err(large());
        }
        if self.matrix {
            return Ok(vec![(
                self.single_name(file, stem)?,
                matrix(table, meta, settings)?,
            )]);
        }
        let names = if let Some(names) = &self.names {
            if names.len() != table.columns.len() {
                return Err(invalid(file, "expected one name per column"));
            }
            check_names(names).map_err(ImportError::Name)?;
            names.clone()
        } else {
            let labels = table
                .columns
                .iter()
                .map(|c| c.label.as_deref())
                .collect::<Vec<_>>();
            column_names(&labels).map_err(ImportError::Name)?
        };
        let preamble = table.metadata.into();
        names
            .into_iter()
            .zip(table.columns)
            .map(|(name, c)| {
                let samples = match c.data {
                    ColumnData::Number(v) => Samples::Float64(v),
                    ColumnData::DateTime(v) => Samples::DateTime(v),
                    ColumnData::Text(v) => Samples::Text(v),
                };
                Ok((
                    name,
                    column(
                        meta, &settings, &preamble, table.rows, c.label, c.unit, samples,
                    )?,
                ))
            })
            .collect()
    }

    fn single_name(&self, file: &str, stem: &str) -> Result<String, ImportError> {
        match self.names.as_deref() {
            None => Ok(stem.into()),
            Some([name]) => {
                check_names(std::slice::from_ref(name)).map_err(ImportError::Name)?;
                Ok(name.clone())
            }
            _ => Err(invalid(file, "expected a single array name")),
        }
    }
}

fn matrix(table: Table, meta: FileMetadata<'_>, mut settings: Value) -> Result<Array, ImportError> {
    let rows = table.rows;
    let columns = table.columns.len();
    let mut labels = Vec::new();
    let mut units = Vec::new();
    let mut data = Vec::new();
    for column in table.columns {
        labels.push(column.label.unwrap_or_default());
        units.push(column.unit.unwrap_or_default());
        data.push(column.data);
    }
    // Move cells into row-major order. All columns must share a storage type.
    macro_rules! assemble {
        ($kind:ident, $storage:ident) => {{
            let mut values = Vec::new();
            values
                .try_reserve_exact(rows * columns)
                .map_err(|_| invalid(meta.name, "cannot allocate the matrix"))?;
            values.resize_with(rows * columns, Default::default);
            for (x, column) in data.into_iter().enumerate() {
                let ColumnData::$kind(cells) = column else {
                    return Err(invalid(meta.name, "matrix columns have different types"));
                };
                for (y, sample) in cells.into_iter().enumerate() {
                    values[y * columns + x] = sample;
                }
            }
            Samples::$storage(values)
        }};
    }
    let samples = match data.first() {
        Some(ColumnData::Number(_)) => assemble!(Number, Float64),
        Some(ColumnData::DateTime(_)) => assemble!(DateTime, DateTime),
        Some(ColumnData::Text(_)) => assemble!(Text, Text),
        None => return Err(invalid(meta.name, "empty matrix")),
    };
    let mut array = Array::new(Shape::Matrix { rows, columns }, samples)
        .map_err(|_| invalid(meta.name, "invalid matrix dimensions"))?;
    if matches!(array.samples(), Samples::DateTime(_)) {
        array.set_unit("s".into());
    } else if units.iter().all(|unit| unit == &units[0]) {
        array.set_unit(units[0].clone());
    }
    settings["layout"] = json!("matrix");
    array.set_note(
        json!({
            "file": meta.name, "modified_ms": meta.modified_ms, "settings": settings,
            "labels": labels, "units": units
        })
        .to_string(),
        table.metadata.into(),
    );
    if table.settings.header > 0 {
        array
            .set_labels(0, Some(labels))
            .map_err(|_| invalid(meta.name, "invalid matrix labels"))?;
    }
    Ok(array)
}
