//! Locate the table without storing a row index or a second copy of it.

use super::{Decimal, Encoding, Separator};
use std::borrow::Cow;

pub(super) fn decode(input: &[u8]) -> Result<(Cow<'_, str>, Encoding, bool), &'static str> {
    if let Some(rest) = input.strip_prefix(b"\xef\xbb\xbf") {
        let text = str::from_utf8(rest).map_err(|_| "invalid UTF-8 after the byte order mark")?;
        return Ok((Cow::Borrowed(text), Encoding::Utf8, true));
    }
    if let Ok(text) = str::from_utf8(input) {
        return Ok((Cow::Borrowed(text), Encoding::Utf8, false));
    }
    // The decoded UTF-8 may take up to three bytes per source byte.
    if input.len() > super::BUDGET / 4 {
        return Err(super::TOO_LARGE);
    }
    let text = encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(input)
        .ok_or("input is neither UTF-8 nor Shift_JIS")?;
    Ok((text, Encoding::ShiftJis, false))
}

fn comment(line: &str) -> Option<char> {
    line.trim_start()
        .chars()
        .next()
        .filter(|c| matches!(c, '#' | '%' | ';'))
}

pub(super) fn lines(text: &str) -> impl Iterator<Item = &str> + Clone {
    text.lines().filter(|line| comment(line).is_none())
}

impl Separator {
    pub(super) fn blank(self, line: &str) -> bool {
        line.trim().is_empty() && !(self == Self::Tab && line.contains('\t'))
    }

    fn matches(self, c: char) -> bool {
        match self {
            Self::Tab => c == '\t',
            Self::Semicolon => c == ';',
            Self::Comma => c == ',',
            Self::Whitespace => matches!(c, ' ' | '\t'),
        }
    }
}

// Quoted fields may contain delimiters and doubled quotes. A physical
// line must be one complete record. Reject an unclosed or stray quote.
fn quoted(line: &str) -> Result<(Cow<'_, str>, &str), &'static str> {
    let mut marks = line[1..].match_indices('"').peekable();
    while let Some((end, _)) = marks.next() {
        if marks.next_if(|&(at, _)| at == end + 1).is_none() {
            let field = &line[1..=end];
            let value = if field.contains('"') {
                Cow::Owned(field.replace("\"\"", "\""))
            } else {
                Cow::Borrowed(field)
            };
            return Ok((value, &line[end + 2..]));
        }
    }
    Err("unclosed quote")
}

pub(super) fn fields(
    line: &str,
    sep: Separator,
) -> impl Iterator<Item = Result<Cow<'_, str>, &'static str>> {
    let whitespace = sep == Separator::Whitespace;
    let delimiter = move |c| sep.matches(c);
    let mut rest = Some(if whitespace {
        line.trim_matches(delimiter)
    } else {
        line
    });
    std::iter::from_fn(move || {
        let line = rest.take()?;
        let (value, tail) = if line.starts_with('"') {
            match quoted(line) {
                Ok(pair) => pair,
                Err(error) => return Some(Err(error)),
            }
        } else {
            let end = line.find(delimiter).unwrap_or(line.len());
            let (field, tail) = line.split_at(end);
            if field.contains('"') {
                return Some(Err("stray quote"));
            }
            (Cow::Borrowed(field), tail)
        };
        if !tail.is_empty() {
            if !tail.starts_with(delimiter) {
                return Some(Err("text after a quoted field"));
            }
            rest = Some(if whitespace {
                tail.trim_start_matches(delimiter)
            } else {
                &tail[1..]
            });
        }
        Some(Ok(value))
    })
}

#[derive(Default, Clone, Copy)]
struct Run {
    skip: usize,
    width: usize,
    height: usize,
    has_content: bool,
}

impl Run {
    fn add(&mut self, line: usize, width: usize) {
        if width != self.width {
            *self = Self {
                skip: line,
                width,
                height: 0,
                has_content: false,
            };
        }
        self.height += 1;
    }
}

const OPTIONS: [Separator; 4] = [
    Separator::Tab,
    Separator::Semicolon,
    Separator::Comma,
    Separator::Whitespace,
];

fn widths(line: &str) -> [usize; 4] {
    // Count all four candidates in one pass on unquoted rows.
    let mut counts = [1, 1, 1, 0];
    let mut space = true;
    for b in line.bytes() {
        match b {
            b'"' => {
                return OPTIONS.map(|sep| {
                    fields(line, sep)
                        .try_fold(0, |n, field| field.map(|_| n + 1))
                        .unwrap_or(0)
                });
            }
            b'\t' => counts[0] += 1,
            b';' => counts[1] += 1,
            b',' => counts[2] += 1,
            _ => {}
        }
        let next = matches!(b, b' ' | b'\t');
        if space && !next {
            counts[3] += 1;
        }
        space = next;
    }
    counts
}

pub(super) struct Layout {
    pub sep: Separator,
    pub decimal: Decimal,
    pub comment: Option<char>,
    pub skip: usize,
    pub width: usize,
    pub height: usize,
}

pub(super) fn find_table(text: &str) -> Result<Layout, &'static str> {
    let mut runs = [Run::default(); 4];
    let mut prefix = None;
    let mut index = 0;
    for line in text.lines() {
        if let Some(c) = comment(line) {
            prefix.get_or_insert(c);
            continue;
        }
        let has_content = !line.trim().is_empty();
        for ((run, sep), width) in runs.iter_mut().zip(OPTIONS).zip(widths(line)) {
            if !sep.blank(line) {
                run.add(index, width);
                run.has_content |= has_content;
            }
        }
        index += 1;
    }

    // max_by_key keeps the last tie, so visit the preferred separator last.
    let (sep, run) = OPTIONS
        .into_iter()
        .zip(runs)
        .rev()
        .filter(|(_, run)| run.width >= 2)
        // Trailing tabs alone cannot displace a table of actual measurements.
        .max_by_key(|(_, run)| (run.has_content, run.height))
        .ok_or("cannot find a table with two or more columns")?;
    if run.skip > 0 {
        check_preamble(text, sep, run)?;
    }
    let decimal = if sep == Separator::Comma {
        Decimal::Point
    } else {
        decimal_separator(lines(text).skip(run.skip))
    };
    Ok(Layout {
        sep,
        decimal,
        comment: prefix,
        skip: run.skip,
        width: run.width,
        height: run.height,
    })
}

// A ragged measurement row can otherwise hide an earlier table by
// turning the entire first part of the file into metadata.
fn check_preamble(text: &str, sep: Separator, run: Run) -> Result<(), &'static str> {
    let decimal = if sep == Separator::Comma {
        Decimal::Point
    } else {
        Decimal::Comma
    };
    let mut rows = lines(text);
    let mut before = Row::default();
    let mut last = Row::default();
    for line in rows.by_ref().take(run.skip).filter(|line| !sep.blank(line)) {
        let row = Row::inspect(line, sep, decimal);
        if row.width >= 2 && last.width >= 2 && (row.numeric || row.bad_quote) {
            return Err("inconsistent column count after data rows");
        }
        before = last;
        last = row;
    }
    // A short or malformed record between two measurement rows is not
    // a new table boundary. Ordinary text metadata can still precede data.
    if before.width == run.width {
        if last.bad_quote {
            return Err("invalid quotes between table rows");
        }
        if before.measurement
            && rows
                .find(|line| !sep.blank(line))
                .is_some_and(|line| Row::inspect(line, sep, decimal).measurement)
        {
            return Err("inconsistent column count between data rows");
        }
    }
    Ok(())
}

#[derive(Default)]
struct Row {
    width: usize,
    numeric: bool,
    measurement: bool,
    bad_quote: bool,
}

impl Row {
    fn inspect(line: &str, sep: Separator, decimal: Decimal) -> Self {
        let mut row = Self {
            numeric: true,
            ..Self::default()
        };
        for field in fields(line, sep) {
            row.width += 1;
            let Ok(value) = field else {
                row.bad_quote = true;
                break;
            };
            if !crate::import::missing(&value) {
                let number = super::Kind::Number.accepts(&value, decimal);
                row.numeric &= number;
                row.measurement |= number || super::Kind::DateTime.accepts(&value, decimal);
            }
        }
        row
    }
}

fn decimal_separator<'a>(lines: impl Iterator<Item = &'a str>) -> Decimal {
    let mut comma = false;
    for line in lines {
        for triple in line.as_bytes().windows(3) {
            if triple[0].is_ascii_digit() && triple[2].is_ascii_digit() {
                match triple[1] {
                    b'.' => return Decimal::Point,
                    b',' => comma = true,
                    _ => {}
                }
            }
        }
    }
    if comma {
        Decimal::Comma
    } else {
        Decimal::Point
    }
}
