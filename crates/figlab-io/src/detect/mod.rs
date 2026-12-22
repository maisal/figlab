//! Automatic detection of a delimited table (spec.md 10.1).
//!
//! Keep the source labels intact. The caller chooses array names and
//! publishes the columns only after the whole table has been read.

mod layout;
mod stream;
mod values;

use crate::ImportError;
use layout::{decode, fields, find_table};
pub use stream::NumericStream;
use values::{Kind, Votes};

/// Text encoding found by the decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// UTF-8, with or without a byte order mark.
    Utf8,
    /// Shift_JIS without replacement characters.
    ShiftJis,
}

impl Encoding {
    /// Spelling for the `encoding` option of `load`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf8",
            Self::ShiftJis => "shift_jis",
        }
    }
}

/// How to split a line into fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Separator {
    /// One tab per separator.
    Tab,
    /// Semicolon.
    Semicolon,
    /// Comma.
    Comma,
    /// A run of spaces or tabs.
    Whitespace,
}

impl Separator {
    /// Spelling for the `sep` option of `load`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tab => "tab",
            Self::Semicolon => "semicolon",
            Self::Comma => "comma",
            Self::Whitespace => "whitespace",
        }
    }
}

/// Decimal separator in numeric fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decimal {
    /// Decimal point.
    Point,
    /// Decimal comma.
    Comma,
}

impl Decimal {
    /// Spelling for the `decimal` option of `load`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Comma => "comma",
        }
    }
}

/// Settings detected for one table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Source encoding.
    pub encoding: Encoding,
    /// Whether the input starts with a UTF-8 byte order mark.
    pub bom: bool,
    /// Field separator.
    pub sep: Separator,
    /// Decimal separator.
    pub decimal: Decimal,
    /// Number of metadata lines, excluding comments.
    pub skip: usize,
    /// First comment prefix seen, if any.
    pub comment: Option<char>,
    /// Number of rows before the data, from zero to two.
    pub header: u8,
}

/// Parsed samples. Every column has one entry per data row.
#[derive(Debug)]
pub enum ColumnData {
    /// Floating-point samples. NaN marks a missing value.
    Number(Vec<f64>),
    /// Seconds since 1970-01-01T00:00:00, with NaN for a missing value.
    DateTime(Vec<f64>),
    /// Original text, with `None` for a missing value.
    Text(Vec<Option<String>>),
}

/// One column in source order.
#[derive(Debug)]
pub struct Column {
    /// Original header field, if the table has a header.
    pub label: Option<String>,
    /// Original unit field, if the table has a unit row.
    pub unit: Option<String>,
    /// Number of missing samples.
    pub missing: usize,
    /// Samples, in file order.
    pub data: ColumnData,
}

/// A complete table with inferred settings, before assigning array names.
#[derive(Debug)]
pub struct Table {
    /// Detected settings.
    pub settings: Settings,
    /// Leading metadata lines in file order, without comments.
    pub metadata: Vec<String>,
    /// Columns in file order.
    pub columns: Vec<Column>,
    /// Number of data rows.
    pub rows: usize,
}

/// Read one delimited table. A decoding or parsing failure gives E5007.
/// UTF-8 input is borrowed while detecting the layout and column types.
/// Only the final typed columns are kept after the call.
pub fn detect_table(input: &[u8], file: &str) -> Result<Table, ImportError> {
    parse(input).map_err(|reason| ImportError::File {
        file: file.to_owned(),
        reason,
    })
}

const BUDGET: usize = 2_000_000_000;
const TOO_LARGE: &str = "table exceeds the import memory budget";

// Use the same conservative 64-bit sizes on native and wasm. Include
// decoded text, owned fields and quote processing. Per column, count the
// column itself, votes, type and both header rows. Assume every data cell
// could hold an optional string until the types are known.
fn check_size(
    input: usize,
    text: usize,
    width: usize,
    height: usize,
    skip: usize,
) -> Result<(), &'static str> {
    let cells = width.checked_mul(height).ok_or(TOO_LARGE)?;
    let mut left = BUDGET;
    for (count, size) in [(input, 1), (text, 3), (width, 256), (skip, 24), (cells, 24)] {
        let bytes = count.checked_mul(size).ok_or(TOO_LARGE)?;
        left = left.checked_sub(bytes).ok_or(TOO_LARGE)?;
    }
    Ok(())
}

fn reserved<T>(count: usize) -> Result<Vec<T>, &'static str> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| TOO_LARGE)?;
    Ok(values)
}

fn parse(input: &[u8]) -> Result<Table, String> {
    let (text, encoding, bom) = decode(input)?;
    check_size(input.len(), text.len(), 0, 0, 0)?;
    let layout = find_table(&text)?;
    check_size(
        input.len(),
        text.len(),
        layout.width,
        layout.height,
        layout.skip,
    )?;
    let sep = layout.sep;
    let decimal = layout.decimal;
    let mut lines = layout::lines(&text);
    let mut metadata = reserved(layout.skip)?;
    metadata.extend(lines.by_ref().take(layout.skip).map(str::to_owned));
    let table = lines.filter(|line| !sep.blank(line));

    // Leave the two possible header rows out of the vote. They only
    // supply a type if the table has no third row.
    let mut front = Vec::new();
    let mut votes = reserved(layout.width)?;
    votes.resize_with(layout.width, Votes::default);
    for (row, line) in table.clone().enumerate() {
        if row < 2 {
            let mut header = reserved(layout.width)?;
            for field in fields(line, sep) {
                header.push(field?);
            }
            front.push(header);
        } else {
            for (vote, field) in votes.iter_mut().zip(fields(line, sep)) {
                vote.add(&field?, decimal);
            }
        }
    }
    if layout.height <= 2 {
        for (vote, field) in votes.iter_mut().zip(front.last().unwrap()) {
            vote.add(field, decimal);
        }
    }
    let mut kinds = reserved(layout.width)?;
    kinds.extend(votes.into_iter().map(Votes::kind));
    let header = front
        .iter()
        .take(layout.height - 1)
        .take_while(|row| {
            row.iter()
                .zip(&kinds)
                .any(|(field, kind)| !kind.accepts(field, decimal))
        })
        .count();
    let rows = layout.height - header;
    let mut columns = reserved(layout.width)?;
    for (index, kind) in kinds.into_iter().enumerate() {
        columns.push(Column {
            label: (header >= 1).then(|| front[0][index].to_string()),
            unit: (header == 2).then(|| front[1][index].to_string()),
            missing: 0,
            data: match kind {
                Kind::Number => ColumnData::Number(reserved(rows)?),
                Kind::DateTime => ColumnData::DateTime(reserved(rows)?),
                Kind::Text => ColumnData::Text(reserved(rows)?),
            },
        });
    }
    for (row, line) in table.skip(header).enumerate() {
        for (index, field) in fields(line, sep).enumerate() {
            columns[index].push(field?, decimal).map_err(|kind| {
                format!(
                    "invalid {kind} in data row {}, column {}",
                    row + 1,
                    index + 1
                )
            })?;
        }
    }
    Ok(Table {
        settings: Settings {
            encoding,
            bom,
            sep,
            decimal,
            skip: layout.skip,
            comment: layout.comment,
            header: header as u8,
        },
        metadata,
        columns,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_oversize_shapes_before_allocating() {
        let mib = 1 << 20;
        assert!(check_size(100 * mib, 100 * mib, 2, 10_000_000, 0).is_ok());
        // A 64 MiB line of commas would need millions of columns.
        assert_eq!(
            check_size(64 * mib, 64 * mib, 64 * mib + 1, 1, 0),
            Err(TOO_LARGE)
        );
        assert_eq!(
            check_size(100 * mib, 100 * mib, 1000, 100_000, 0),
            Err(TOO_LARGE)
        );
        assert_eq!(
            check_size(100 * mib, 100 * mib, 2, 1, 100 * mib),
            Err(TOO_LARGE)
        );
        assert_eq!(check_size(0, 0, usize::MAX, 2, 0), Err(TOO_LARGE));
        assert_eq!(check_size(0, usize::MAX, 1, 1, 0), Err(TOO_LARGE));
    }
}
