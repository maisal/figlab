//! The numeric subset of the NPY header dictionary. See docs/npy.md.

use super::{DType, Shape, invalid};
use std::io::{self, Read};

const MAGIC: &[u8] = b"\x93NUMPY";
const MAX_HEADER: usize = 10_000;

pub(super) struct Header {
    pub offset: usize,
    pub dtype: DType,
    pub shape: Shape,
    pub fortran: bool,
    pub big_endian: bool,
}

pub(super) fn read(mut input: impl Read) -> io::Result<Header> {
    let mut prefix = [0; 8];
    input.read_exact(&mut prefix)?;
    if !prefix.starts_with(MAGIC) {
        return Err(invalid("missing NumPy signature"));
    }
    let length_bytes = match prefix[6..] {
        [1, 0] => 2,
        [2 | 3, 0] => 4,
        _ => return Err(invalid("unsupported NumPy file version")),
    };
    let mut size = [0; 4];
    input.read_exact(&mut size[..length_bytes])?;
    let length = u32::from_le_bytes(size) as usize;
    if length > MAX_HEADER {
        return Err(invalid("NumPy header is too long"));
    }
    // The original format used 16 bytes. Newer NumPy uses 64.
    let offset = 8 + length_bytes + length;
    if !offset.is_multiple_of(16) {
        return Err(invalid("unaligned NumPy data offset"));
    }
    let mut bytes = [0; MAX_HEADER];
    input.read_exact(&mut bytes[..length])?;
    let (descr, shape, fortran) = str::from_utf8(&bytes[..length])
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .and_then(|s| Parser(s).dictionary())
        .ok_or_else(|| invalid("invalid NumPy header or unsupported array shape"))?;
    let (dtype, big_endian) =
        descriptor(descr).ok_or_else(|| invalid("unsupported NumPy dtype"))?;
    Ok(Header {
        offset,
        dtype,
        shape,
        fortran,
        big_endian,
    })
}

fn descriptor(text: &str) -> Option<(DType, bool)> {
    let (&order, kind) = text.as_bytes().split_first()?;
    let dtype = match kind {
        b"i1" => DType::I8,
        b"u1" => DType::U8,
        b"i2" => DType::I16,
        b"u2" => DType::U16,
        b"i4" => DType::I32,
        b"u4" => DType::U32,
        b"i8" => DType::I64,
        b"u8" => DType::U64,
        b"f4" => DType::F32,
        b"f8" => DType::F64,
        b"c16" => DType::Complex128,
        _ => return None,
    };
    match order {
        b'<' | b'>' => Some((dtype, order == b'>')),
        b'|' if dtype.width() == 1 => Some((dtype, false)),
        _ => None,
    }
}

// Accept the three fields in any order. Never evaluate a Python expression.
struct Parser<'a>(&'a str);

impl<'a> Parser<'a> {
    fn dictionary(mut self) -> Option<(&'a str, Shape, bool)> {
        let (mut descr, mut shape, mut fortran) = (None, None, None);
        self.expect("{")?;
        for i in 0..3 {
            if i > 0 {
                self.expect(",")?;
            }
            let key = self.quoted()?;
            self.expect(":")?;
            match key {
                "descr" => descr = Some(self.quoted()?),
                "fortran_order" => {
                    fortran = Some(if self.take("True") {
                        true
                    } else {
                        self.expect("False")?;
                        false
                    });
                }
                "shape" => shape = Some(self.shape()?),
                _ => return None,
            }
        }
        self.take(",");
        self.expect("}")?;
        if !self.0.trim_matches(' ').is_empty() {
            return None;
        }
        // Three keys are required, so a duplicate also fails here.
        Some((descr?, shape?, fortran?))
    }

    fn shape(&mut self) -> Option<Shape> {
        self.expect("(")?;
        let rows = self.dimension()?;
        self.expect(",")?;
        if self.take(")") {
            return Some(Shape::Vector(rows));
        }
        let columns = self.dimension()?;
        self.take(",");
        self.expect(")")?;
        Some(Shape::Matrix { rows, columns })
    }

    fn dimension(&mut self) -> Option<usize> {
        self.space();
        let count = self.0.bytes().take_while(u8::is_ascii_digit).count();
        let (number, rest) = self.0.split_at(count);
        if count == 0 || (count > 1 && number.starts_with('0')) {
            return None;
        }
        self.0 = rest;
        // All remaining failures are overflows. Keep oversized dimensions
        // on the same memory-limit path on wasm32 and native.
        Some(number.parse().unwrap_or(usize::MAX))
    }

    fn quoted(&mut self) -> Option<&'a str> {
        self.space();
        let quote = self.0.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let (word, rest) = self.0[1..].split_once(quote)?;
        self.0 = rest;
        Some(word)
    }

    fn space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\n']);
    }

    fn expect(&mut self, token: &str) -> Option<()> {
        self.take(token).then_some(())
    }

    fn take(&mut self, token: &str) -> bool {
        self.space();
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
}

pub(super) fn encode(dtype: DType, shape: Shape) -> Vec<u8> {
    let descr = match dtype {
        DType::I8 => "|i1",
        DType::U8 => "|u1",
        DType::I16 => "<i2",
        DType::U16 => "<u2",
        DType::I32 => "<i4",
        DType::U32 => "<u4",
        DType::I64 => "<i8",
        DType::U64 => "<u8",
        DType::F32 => "<f4",
        DType::F64 => "<f8",
        DType::Complex128 => "<c16",
    };
    let shape = match shape {
        Shape::Vector(len) => format!("({len},)"),
        Shape::Matrix { rows, columns } => format!("({rows}, {columns})"),
    };
    let text = format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {shape}, }}");
    // A numeric 1D or 2D descriptor always fits in a version 1.0 header.
    let offset = (10 + text.len() + 1).next_multiple_of(64);
    let mut bytes = Vec::with_capacity(offset);
    bytes.extend(MAGIC);
    bytes.extend([1, 0]);
    bytes.extend(((offset - 10) as u16).to_le_bytes());
    bytes.extend(text.as_bytes());
    bytes.resize(offset - 1, b' ');
    bytes.push(b'\n');
    bytes
}
