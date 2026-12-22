//! Classify cells and parse them into typed columns.

use super::{Column, ColumnData, Decimal, Overrides};
use std::borrow::Cow;

#[derive(Clone, Copy)]
pub(super) struct Format<'a> {
    pub decimal: Decimal,
    pub options: &'a Overrides,
}

impl Format<'_> {
    pub fn absent(self, field: &str) -> bool {
        let text = field.trim();
        match &self.options.missing {
            None => crate::import::missing(text),
            Some(markers) => text.is_empty() || markers.contains(text),
        }
    }

    fn number(self, field: &str) -> Option<f64> {
        if self.absent(field) {
            return Some(f64::NAN);
        }
        if self.options.decimal == Some(Decimal::Comma) && field.contains('.') {
            return None;
        }
        let value = if self.decimal == Decimal::Comma && field.contains(',') {
            crate::import::number(&field.replace(',', "."))
        } else {
            crate::import::number(field)
        };
        // An explicit list can remove a default marker such as NA.
        value.filter(|v| !v.is_nan())
    }
}

pub(super) enum Kind {
    Number,
    DateTime,
    Text,
}

impl Kind {
    pub fn accepts(&self, field: &str, format: Format<'_>) -> bool {
        match self {
            Self::Number => format.number(field).is_some(),
            Self::DateTime => format.absent(field) || datetime(field.trim()).is_some(),
            Self::Text => true,
        }
    }
}

#[derive(Default)]
pub(super) struct Votes {
    number: usize,
    datetime: usize,
    text: usize,
}

impl Votes {
    pub fn add(&mut self, field: &str, format: Format<'_>) {
        if let Some(n) = format.number(field) {
            if !n.is_nan() {
                self.number += 1;
            }
        } else if datetime(field.trim()).is_some() {
            self.datetime += 1;
        } else {
            self.text += 1;
        }
    }

    pub fn kind(self) -> Kind {
        if self.number == 0 && self.datetime == 0 && self.text == 0
            || self.number > self.datetime.max(self.text)
        {
            Kind::Number
        } else if self.datetime > self.number.max(self.text) {
            Kind::DateTime
        } else {
            Kind::Text
        }
    }
}

impl Column {
    pub(super) fn push(
        &mut self,
        field: Cow<'_, str>,
        format: Format<'_>,
    ) -> Result<(), &'static str> {
        let absent = format.absent(&field);
        self.missing += usize::from(absent);
        match &mut self.data {
            ColumnData::Number(samples) => samples.push(format.number(&field).ok_or("number")?),
            ColumnData::DateTime(samples) => samples.push(if absent {
                f64::NAN
            } else {
                datetime(field.trim()).ok_or("date-time")?
            }),
            ColumnData::Text(samples) => samples.push((!absent).then(|| field.into_owned())),
        }
        Ok(())
    }
}

// Use the Gregorian calendar without a host time zone or locale so the
// same file produces the same seconds on native and wasm builds.
pub(super) fn datetime(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    if b.len() != 19
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let digits = |part: &[u8]| {
        part.iter().try_fold(0i64, |n, &byte| {
            byte.is_ascii_digit()
                .then(|| n * 10 + i64::from(byte - b'0'))
        })
    };
    let year = digits(&b[..4])?;
    let month = digits(&b[5..7])?;
    let day = digits(&b[8..10])?;
    let hour = digits(&b[11..13])?;
    let minute = digits(&b[14..16])?;
    let second = digits(&b[17..])?;
    if year == 0 || !(1..=12).contains(&month) || hour >= 24 || minute >= 60 || second >= 60 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let lengths = [
        31,
        28 + i64::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let index = month as usize - 1;
    if day == 0 || day > lengths[index] {
        return None;
    }
    let days_before = |year: i64| {
        let y = year - 1;
        365 * y + y / 4 - y / 100 + y / 400
    };
    let days =
        days_before(year) - days_before(1970) + lengths[..index].iter().sum::<i64>() + day - 1;
    Some((days * 86_400 + hour * 3600 + minute * 60 + second) as f64)
}
