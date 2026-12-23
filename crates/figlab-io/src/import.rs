//! The one-header UTF-8 CSV format used by M2 (spec.md Section 10).

use csv::{ReaderBuilder, StringRecord};
use figlab_core::array::NumericArray;
use figlab_core::data::WriteError;
use figlab_core::names::NameError;
use figlab_core::store::{OnConflict, Store};
use std::io::Read;
use std::sync::Arc;

/// The host supplies the same metadata for a local file or a browser File.
#[derive(Debug, Clone, Copy)]
pub struct FileMetadata<'a> {
    /// Original file name.
    pub name: &'a str,
    /// Last modification time in milliseconds since the Unix epoch.
    pub modified_ms: i64,
}

/// The arrays are in the store. Return their names in source order so that
/// the second column can be plotted against the first without sorting names.
#[derive(Debug, PartialEq, Eq)]
pub struct ImportedCsv {
    /// Local names in the current folder, in header order.
    pub columns: Vec<String>,
    /// Number of data rows, including missing samples.
    pub rows: usize,
    /// Whether the file started with a UTF-8 byte order mark.
    pub bom: bool,
}

/// A failed import. The host can attach a command location.
#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    /// The file was unreadable or malformed.
    File {
        /// Source file name.
        file: String,
        /// Reason for E5007.
        reason: String,
    },
    /// A name conflict in the header or the current folder.
    Name(NameError),
}

impl ImportError {
    /// Diagnostic identifier in spec/errors.json.
    pub fn code(&self) -> &'static str {
        match self {
            Self::File { .. } => "E5007",
            Self::Name(error) => error.code(),
        }
    }
}

/// Read numeric columns with one row of local names. Publish them together
/// only after the entire file and all destination names have been checked.
pub fn import_csv(
    store: &mut Store,
    mut input: impl Read,
    file: FileMetadata<'_>,
    policy: OnConflict,
) -> Result<ImportedCsv, ImportError> {
    let invalid = |reason: String| ImportError::File {
        file: file.name.to_owned(),
        reason,
    };
    // csv needs all three BOM bytes in its first read. Include the byte
    // after the mark too, since an empty chunk after stripping means EOF.
    let mut prefix = Vec::with_capacity(4);
    input
        .by_ref()
        .take(4)
        .read_to_end(&mut prefix)
        .map_err(|e| invalid(e.to_string()))?;
    let bom = prefix.starts_with(b"\xef\xbb\xbf");
    let mut csv = ReaderBuilder::new()
        .quoting(false)
        .from_reader(prefix.as_slice().chain(input));
    let mut columns = Vec::new();
    for field in csv.headers().map_err(|e| invalid(e.to_string()))? {
        let name = unquote(field).ok_or_else(|| invalid("invalid quotes in the header".into()))?;
        columns.push(name.to_owned());
    }
    if columns.is_empty() {
        return Err(invalid("missing CSV header".into()));
    }

    let mut data = vec![Vec::new(); columns.len()];
    let mut row = StringRecord::new();
    let mut rows = 0;
    while csv
        .read_record(&mut row)
        .map_err(|e| invalid(e.to_string()))?
    {
        rows += 1;
        for (index, field) in row.iter().enumerate() {
            let value = unquote(field).and_then(number).ok_or_else(|| {
                invalid(format!(
                    "invalid number in data row {rows}, column {}",
                    index + 1
                ))
            })?;
            data[index].push(value);
        }
    }
    if rows == 0 {
        return Err(invalid("missing CSV data".into()));
    }
    let name = file.name.replace('\\', "\\\\").replace('"', "\\\"");
    let note = Arc::new(format!(
        "file=\"{name}\" modified_ms={} format=csv layout=columns encoding=utf8 bom={bom} \
         sep=comma decimal=point header=1 skip=0 comment=none missing=default",
        file.modified_ms
    ));
    let arrays = columns.iter().cloned().zip(data).map(|(name, samples)| {
        let mut array = NumericArray::new(samples);
        array.note = Arc::clone(&note);
        (name, array)
    });
    store
        .insert_columns(arrays, policy)
        .map_err(|error| match error {
            WriteError::Name(NameError::Invalid(name) | NameError::TooLong(name)) => {
                invalid(format!("invalid CSV column name {name:?}"))
            }
            WriteError::Name(other) => ImportError::Name(other),
            _ => invalid("invalid CSV column size".into()),
        })?;
    Ok(ImportedCsv { columns, rows, bom })
}

// The csv crate accepts even an unclosed quote. In this subset, neither a
// name nor a number can contain a comma, newline or quote. Read raw fields
// and accept only a single pair of surrounding quotes.
fn unquote(field: &str) -> Option<&str> {
    let inner = match field.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"')?,
        None => field,
    };
    (!inner.contains('"')).then_some(inner)
}

pub(super) fn missing(field: &str) -> bool {
    matches!(field.trim(), "" | "NaN" | "nan" | "NA" | "N/A" | "-")
}

pub(super) fn number(field: &str) -> Option<f64> {
    match field.trim() {
        text if missing(text) => Some(f64::NAN),
        "inf" | "+inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        text => text.parse::<f64>().ok().filter(|v| v.is_finite()),
    }
}
