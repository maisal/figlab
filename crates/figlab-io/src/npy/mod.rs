//! Numeric NumPy files for imports and projects (spec.md 10 and 11).
//!
//! See docs/npy.md for supported descriptors and limits. A host maps a
//! failed read or write to E5007 with the file name and I/O error.

mod header;
pub(crate) mod project;

use std::io::{self, Read, Write};

/// NumPy element types supported by figlab. Integers remain integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DType {
    /// Signed 8-bit integer.
    I8,
    /// Signed 16-bit integer.
    I16,
    /// Signed 32-bit integer.
    I32,
    /// Signed 64-bit integer.
    I64,
    /// Unsigned 8-bit integer.
    U8,
    /// Unsigned 16-bit integer.
    U16,
    /// Unsigned 32-bit integer.
    U32,
    /// Unsigned 64-bit integer.
    U64,
    /// IEEE binary32.
    F32,
    /// IEEE binary64.
    F64,
    /// A pair of binary64 values, real part first.
    Complex128,
}

impl DType {
    /// Number of bytes in one element.
    pub fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::I64 | Self::U64 | Self::F64 => 8,
            Self::Complex128 => 16,
        }
    }
}

/// File dimensions in NumPy order. A single column can be either rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A vector of the given length.
    Vector(usize),
    /// A matrix with columns along x and rows along y.
    Matrix {
        /// Number of rows.
        rows: usize,
        /// Number of columns.
        columns: usize,
    },
}

// Apply the same limit on both targets, even to an empty matrix's other
// dimension. The caller may have much less space left (spec.md 13).
const LIMIT: usize = 2_000_000_000;

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

impl Shape {
    fn payload_len(self, dtype: DType) -> io::Result<usize> {
        let (rows, columns) = match self {
            Self::Vector(n) => (n, 1),
            Self::Matrix { rows, columns } => (rows, columns),
        };
        rows.checked_mul(columns)
            .and_then(|n| n.checked_mul(dtype.width()))
            .filter(|&bytes| rows <= LIMIT && columns <= LIMIT && bytes <= LIMIT)
            .ok_or_else(|| invalid("NumPy array exceeds the memory limit"))
    }
}

/// Numeric data without NumPy header bytes or project metadata.
#[derive(Debug, PartialEq, Eq)]
pub struct Array {
    /// Original element type.
    pub dtype: DType,
    /// Dimensions in the original order.
    pub shape: Shape,
    /// Little-endian elements in C order (columns vary fastest).
    pub data: Vec<u8>,
}

impl Array {
    pub(crate) fn into_samples(self) -> io::Result<figlab_core::data::Samples> {
        project::decode(self)
    }
}

/// Read exactly one file. Pass the known file length and the remaining
/// number of bytes available for the decoded array.
pub fn read(mut input: impl Read, file_size: u64, budget: usize) -> io::Result<Array> {
    let mut decoder = Decoder::new(&mut input, file_size, budget)?;
    io::copy(&mut input, &mut decoder)?;
    decoder.finish()
}

/// Read the header, then feed successive payload chunks with [`Write::write_all`].
/// The data stays private until [`Self::finish`]. Drop to cancel.
pub struct Decoder {
    offset: usize,
    array: Array,
    fortran: bool,
    big_endian: bool,
    received: usize,
}

impl Decoder {
    /// Read just the header from the start of the file. Validate the shape,
    /// file length and payload budget before allocating the result.
    pub fn new(input: impl Read, file_size: u64, budget: usize) -> io::Result<Self> {
        let header = header::read(input)?;
        let len = header.shape.payload_len(header.dtype)?;
        if file_size != (header.offset + len) as u64 {
            return Err(invalid("NumPy file length does not match its header"));
        }
        if len > budget {
            return Err(invalid("NumPy array exceeds the available memory budget"));
        }
        let mut data = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| io::Error::other("cannot allocate the NumPy array"))?;
        data.resize(len, 0);
        Ok(Self {
            offset: header.offset,
            array: Array {
                dtype: header.dtype,
                shape: header.shape,
                data,
            },
            fortran: header.fortran,
            big_endian: header.big_endian,
            received: 0,
        })
    }

    /// First byte to request from the file after feeding the header.
    pub fn data_offset(&self) -> usize {
        self.offset
    }

    /// Return a complete array. Never publish a truncated payload.
    pub fn finish(mut self) -> io::Result<Array> {
        if self.received != self.array.data.len() {
            return Err(invalid("wrong number of NumPy data bytes"));
        }
        if self.big_endian {
            // Reverse the halves of a complex number separately to keep the
            // real and imaginary parts in their original order.
            let width = self.array.dtype.width().min(8);
            for scalar in self.array.data.chunks_exact_mut(width) {
                scalar.reverse();
            }
        }
        Ok(self.array)
    }
}

impl Write for Decoder {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let start = self.received;
        self.received = start.saturating_add(buf.len());
        if self.received > self.array.data.len() {
            return Err(invalid("extra bytes after the NumPy array"));
        }
        if self.fortran
            && let Shape::Matrix { rows, columns } = self.array.shape
        {
            // Scatter directly into the final buffer. A chunk boundary may
            // split an element. Empty matrices never enter this loop.
            let width = self.array.dtype.width();
            let mut pos = start;
            let mut rest = buf;
            while !rest.is_empty() {
                let element = pos / width;
                let within = pos % width;
                let dest = (element % rows * columns + element / rows) * width + within;
                let count = (width - within).min(rest.len());
                self.array.data[dest..dest + count].copy_from_slice(&rest[..count]);
                rest = &rest[count..];
                pos += count;
            }
        } else {
            self.array.data[start..self.received].copy_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Write a complete NumPy file from little-endian bytes in C order.
/// A shape or length error leaves the writer untouched.
pub fn write(mut output: impl Write, dtype: DType, shape: Shape, data: &[u8]) -> io::Result<()> {
    if shape.payload_len(dtype)? != data.len() {
        return Err(invalid("wrong number of NumPy data bytes"));
    }
    output.write_all(&header::encode(dtype, shape))?;
    for chunk in data.chunks(64 * 1024) {
        output.write_all(chunk)?;
    }
    Ok(())
}
