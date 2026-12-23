//! Read a common numeric table once, without retaining the source bytes.

use super::{
    Column, ColumnData, Decimal, Encoding, Separator, Settings, Table, check_budget, reserved,
};
use crate::import::number;

// Bound the unfinished record even if there is no newline in the file.
// Longer lines still work through detect_table.
const MAX_RECORD: usize = 64 * 1024;

/// An incremental reader for UTF-8 CSV with one header and numeric data.
/// Pass every byte in order. If either method requests a fallback, reread
/// the file with [`super::detect_table`] for full detection and diagnostics.
/// Dropping the reader cancels the import without publishing any columns.
pub struct NumericStream {
    size: usize,
    budget: usize,
    remaining: Option<usize>,
    partial: Vec<u8>,
    table: Option<Table>,
}

impl NumericStream {
    /// Start a file of exactly `file_size` bytes, including any byte order mark.
    pub fn new(file_size: usize) -> Self {
        Self::with_budget(file_size, super::BUDGET)
    }

    /// Check the header and each growing column against the remaining
    /// budget while the active project and previous plot are still live.
    pub fn with_budget(file_size: usize, budget: usize) -> Self {
        Self {
            size: file_size,
            budget: budget.min(super::BUDGET),
            remaining: Some(file_size),
            partial: Vec::new(),
            table: None,
        }
    }

    /// Read a chunk. A false result discards all unpublished columns and
    /// requests a fallback. No later chunk can restart this reader.
    pub fn push(&mut self, bytes: &[u8]) -> bool {
        if self.consume(bytes).is_none() {
            self.remaining = None;
            self.table = None;
            return false;
        }
        true
    }

    fn consume(&mut self, bytes: &[u8]) -> Option<()> {
        self.remaining = Some(self.remaining?.checked_sub(bytes.len())?);
        for part in bytes.split_inclusive(|&b| b == b'\n') {
            let end = part.ends_with(b"\n");
            let part = part.strip_suffix(b"\n").unwrap_or(part);
            if part.len() > MAX_RECORD - self.partial.len() {
                return None;
            }
            // Decode complete records only. Even the BOM or one UTF-8
            // character can span several chunks.
            let line = if end && self.partial.is_empty() {
                part
            } else {
                self.partial.try_reserve(part.len()).ok()?;
                self.partial.extend_from_slice(part);
                if !end {
                    break;
                }
                self.partial.as_slice()
            };
            record(
                &mut self.table,
                self.size,
                self.budget,
                line.strip_suffix(b"\r").unwrap_or(line),
            )?;
            self.partial.clear();
        }
        Some(())
    }

    /// Return the complete table or request a fallback. A short read or a
    /// bad final record cannot turn a valid prefix into a successful import.
    pub fn finish(mut self) -> Option<Table> {
        if self.remaining? != 0 {
            return None;
        }
        if !self.partial.is_empty() {
            record(&mut self.table, self.size, self.budget, &self.partial)?;
        }
        self.table.filter(|table| table.rows > 0)
    }
}

fn record(table: &mut Option<Table>, size: usize, budget: usize, bytes: &[u8]) -> Option<()> {
    let line = str::from_utf8(bytes).ok()?;
    let Some(table) = table else {
        *table = Some(header(size, budget, line)?);
        return Some(());
    };
    if line.is_empty() {
        return Some(());
    }
    // Count the header and the incoming row. Use the same memory check as
    // full detection before any column grows.
    check_budget(size, size, table.columns.len(), table.rows + 2, 0, budget).ok()?;
    let mut fields = line.split(',');
    for column in &mut table.columns {
        let value = number(fields.next()?)?;
        let ColumnData::Number(samples) = &mut column.data else {
            return None;
        };
        samples.try_reserve(1).ok()?;
        samples.push(value);
        column.missing += usize::from(value.is_nan());
    }
    if fields.next().is_some() {
        return None;
    }
    table.rows += 1;
    Some(())
}

fn header(size: usize, budget: usize, line: &str) -> Option<Table> {
    let bom = line.starts_with('\u{feff}');
    let line = line.strip_prefix('\u{feff}').unwrap_or(line);
    // Comma must win every delimiter tie. Tab and semicolon both have
    // higher priority, so neither may separate fields on the first line.
    if line.contains(['"', '\t', ';']) || line.trim_start().starts_with(['#', '%']) {
        return None;
    }
    let width = line.split(',').count();
    if width < 2 || line.split(',').all(|field| number(field).is_some()) {
        return None;
    }
    check_budget(size, size, width, 1, 0, budget).ok()?;
    let mut columns = reserved(width).ok()?;
    for label in line.split(',') {
        columns.push(Column {
            label: Some(label.to_owned()),
            unit: None,
            missing: 0,
            data: ColumnData::Number(Vec::new()),
        });
    }
    Some(Table {
        settings: Settings {
            encoding: Encoding::Utf8,
            bom,
            sep: Separator::Comma,
            decimal: Decimal::Point,
            skip: 0,
            comment: None,
            header: 1,
        },
        metadata: Vec::new(),
        columns,
        rows: 0,
    })
}
