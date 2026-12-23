//! Project files always use the writer's C order and little-endian encoding.
//! Convert a sample at a time in a bounded buffer, without a second payload.

use super::{DType, Shape, header, invalid};
use figlab_core::{data::Samples, shaped};
use std::io::{self, BufReader, BufWriter, Read, Write};

fn dimensions(shape: shaped::Shape) -> Shape {
    match shape {
        shaped::Shape::Vector(n) => Shape::Vector(n),
        shaped::Shape::Matrix { columns, rows } => Shape::Matrix { rows, columns },
    }
}

trait LittleEndian: Sized {
    fn read(input: &mut impl Read) -> io::Result<Self>;
    fn write(&self, output: &mut impl Write) -> io::Result<()>;
}

macro_rules! scalars {
    ($($ty:ty),+) => {$(
        impl LittleEndian for $ty {
            fn read(input: &mut impl Read) -> io::Result<Self> {
                let mut bytes = [0; size_of::<Self>()];
                input.read_exact(&mut bytes)?;
                Ok(Self::from_le_bytes(bytes))
            }

            fn write(&self, output: &mut impl Write) -> io::Result<()> {
                output.write_all(&self.to_le_bytes())
            }
        }
    )+};
}

scalars!(i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);

impl LittleEndian for [f64; 2] {
    fn read(input: &mut impl Read) -> io::Result<Self> {
        Ok([f64::read(input)?, f64::read(input)?])
    }

    fn write(&self, output: &mut impl Write) -> io::Result<()> {
        self[0].write(output)?;
        self[1].write(output)
    }
}

fn samples<T: LittleEndian>(mut input: impl Read, n: usize) -> io::Result<Vec<T>> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(n)
        .map_err(|_| io::Error::other("cannot allocate project samples"))?;
    for _ in 0..n {
        values.push(T::read(&mut input)?);
    }
    Ok(values)
}

// Keep the project spelling, storage representation and NumPy descriptor
// together. Dates use binary64 seconds, distinguished by the JSON sidecar.
macro_rules! numeric {
    ($($kind:ident: $dtype:ident => $name:literal),+ $(,)?) => {
        // The external format alone has no date-time sidecar. Take
        // the first spelling of a type (binary64 for F64).
        pub(super) fn decode(input: super::Array) -> io::Result<Samples> {
            let n = input.data.len() / input.dtype.width();
            $(if input.dtype == DType::$dtype {
                return Ok(Samples::$kind(samples(&input.data[..], n)?));
            })+
            Err(invalid("unknown NumPy type"))
        }

        pub(crate) fn kind(samples: &Samples) -> &'static str {
            match samples {
                $(Samples::$kind(_) => $name,)+
                Samples::Text(_) => "string",
            }
        }

        pub(crate) fn write(output: &mut dyn Write, shape: shaped::Shape, values: &Samples) -> io::Result<()> {
            let mut output = BufWriter::with_capacity(65536, output);
            let shape = dimensions(shape);
            match values {
                $(Samples::$kind(v) => {
                    output.write_all(&header::encode(DType::$dtype, shape))?;
                    for sample in v {
                        sample.write(&mut output)?;
                    }
                },)+
                Samples::Text(_) => return Err(invalid("text needs a JSON file")),
            }
            output.flush()
        }

        pub(crate) fn read(
            input: impl Read, size: u64, shape: shaped::Shape, name: &str, budget: usize,
        ) -> io::Result<Samples> {
            let mut input = BufReader::with_capacity(65536, input);
            let file = header::read(&mut input)?;
            let len = file.shape.payload_len(file.dtype)?;
            if file.shape != dimensions(shape) || file.fortran || file.big_endian ||
                size != (file.offset + len) as u64 || len > budget {
                return Err(invalid("invalid project NumPy layout or size"));
            }
            let n = len / file.dtype.width();
            Ok(match (name, file.dtype) {
                $(($name, DType::$dtype) => Samples::$kind(samples(&mut input, n)?),)+
                _ => return Err(invalid("project sidecar disagrees with NumPy type")),
            })
        }
    };
}

numeric! {
    Int8: I8 => "int8", Int16: I16 => "int16", Int32: I32 => "int32", Int64: I64 => "int64",
    Uint8: U8 => "uint8", Uint16: U16 => "uint16", Uint32: U32 => "uint32", Uint64: U64 => "uint64",
    Float32: F32 => "float32", Float64: F64 => "float64", DateTime: F64 => "datetime",
    Complex128: Complex128 => "complex128",
}
