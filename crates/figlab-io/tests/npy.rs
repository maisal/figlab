//! Numeric files exchanged with NumPy. See docs/npy.md.

use figlab_io::npy::{
    Array, DType, Decoder,
    Shape::{Matrix, Vector},
    read, write,
};
use std::io::{self, Read, Write};

fn load(bytes: &[u8]) -> io::Result<Array> {
    read(bytes, bytes.len() as u64, bytes.len())
}

// NumPy 1.23.5, np.save of the following arrays with allow_pickle=False.
// Keep the exact header and padding as an independent check of the writer.
#[test]
fn numpy_vector_matches_byte_for_byte() {
    // np.array([0, 1, 255], dtype='|u1')
    let bytes = [
        b"\x93NUMPY\x01\x00v\x00{'descr': '|u1', 'fortran_order': False, 'shape': (3,), }"
            .as_slice(),
        &[b' '; 60],
        b"\n\x00\x01\xff",
    ]
    .concat();
    let mut output = Vec::new();
    write(&mut output, DType::U8, Vector(3), &[0, 1, 255]).unwrap();
    assert_eq!(output, bytes);
    assert_eq!(
        load(&bytes).unwrap(),
        Array {
            dtype: DType::U8,
            shape: Vector(3),
            data: vec![0, 1, 255],
        }
    );
}

#[test]
fn numpy_fortran_matrix_in_arbitrary_chunks() {
    // np.array([[1, -2], [0x1234, -1], [45, 12]], dtype='>i2', order='F')
    let bytes = [
        b"\x93NUMPY\x01\x00v\x00{'descr': '>i2', 'fortran_order': True, 'shape': (3, 2), }"
            .as_slice(),
        &[b' '; 59],
        b"\n\x00\x01\x12\x34\x00\x2d\xff\xfe\xff\xff\x00\x0c",
    ]
    .concat();
    let expected = Array {
        dtype: DType::I16,
        shape: Matrix {
            rows: 3,
            columns: 2,
        },
        data: [1_i16, -2, 0x1234, -1, 45, 12]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect(),
    };
    assert_eq!(load(&bytes).unwrap(), expected);
    for size in 1..=12 {
        let mut decoder = Decoder::new(&bytes[..128], 140, 12).unwrap();
        assert_eq!(decoder.data_offset(), 128);
        for part in bytes[decoder.data_offset()..].chunks(size) {
            decoder.write_all(part).unwrap();
        }
        assert_eq!(decoder.finish().unwrap(), expected);
    }
}

#[test]
fn preserve_exact_bits_for_every_storage_type() {
    use DType::*;
    for (dtype, descr) in [
        (I8, "|i1"),
        (U8, "|u1"),
        (I16, "<i2"),
        (U16, "<u2"),
        (I32, "<i4"),
        (U32, "<u4"),
        (I64, "<i8"),
        (U64, "<u8"),
        (F32, "<f4"),
        (F64, "<f8"),
        (Complex128, "<c16"),
    ] {
        let width: usize = descr[2..].parse().unwrap();
        let values = [
            (-0.0_f64).to_bits(),
            f64::INFINITY.to_bits(),
            f64::NEG_INFINITY.to_bits(),
            0x7ff8_1111_2222_3333,
            u64::MAX,
            i64::MAX as u64,
        ];
        let data = values
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect::<Vec<_>>();
        for shape in [
            Vector(data.len() / width),
            Matrix {
                rows: 1,
                columns: data.len() / width,
            },
        ] {
            let mut bytes = Vec::new();
            write(&mut bytes, dtype, shape, &data).unwrap();
            assert!(
                bytes[10..128]
                    .windows(descr.len())
                    .any(|s| s == descr.as_bytes())
            );
            let decoded = load(&bytes).unwrap();
            assert_eq!(decoded.dtype, dtype);
            assert_eq!(decoded.shape, shape);
            assert_eq!(decoded.data, data);
        }
    }
}

// Build noncanonical headers separately from the production encoder.
fn file(version: u8, dict: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = b"\x93NUMPY".to_vec();
    bytes.extend([version, 0]);
    let width = if version == 1 { 2 } else { 4 };
    let offset = (8 + width + dict.len() + 1).next_multiple_of(16);
    let size = (offset - 8 - width) as u32;
    bytes.extend(&size.to_le_bytes()[..width]);
    bytes.extend(dict.as_bytes());
    bytes.resize(offset - 1, b' ');
    bytes.push(b'\n');
    bytes.extend(data);
    bytes
}

#[test]
fn swap_big_endian_real_values_without_rounding() {
    for (kind, bytes, expected) in [
        (
            ">f4",
            [0x7fa0_00ab_u32, 1].map(u32::to_be_bytes).concat(),
            [0x7fa0_00ab_u32, 1].map(u32::to_le_bytes).concat(),
        ),
        (
            ">f8",
            [-0.0_f64, 1.5].map(f64::to_be_bytes).concat(),
            [-0.0_f64, 1.5].map(f64::to_le_bytes).concat(),
        ),
    ] {
        let dict = format!("{{'descr':'{kind}','shape':(2,),'fortran_order':False}}");
        let decoded = load(&file(1, &dict, &bytes)).unwrap();
        assert_eq!(decoded.data, expected);
    }
}

#[test]
fn accept_all_versions_and_swap_each_component_of_complex_values() {
    let dict = r#"{"shape":(1,1,), "fortran_order":False,"descr":">c16"}"#;
    let real = (-0.0_f64).to_bits();
    let imaginary = 0x7ff8_0000_0000_aabb_u64;
    for version in [1, 2, 3] {
        let payload = [real.to_be_bytes(), imaginary.to_be_bytes()].concat();
        let decoded = load(&file(version, dict, &payload)).unwrap();
        assert_eq!(decoded.dtype, DType::Complex128);
        assert_eq!(
            decoded.shape,
            Matrix {
                rows: 1,
                columns: 1
            }
        );
        assert_eq!(
            decoded.data,
            [real.to_le_bytes(), imaginary.to_le_bytes()].concat()
        );
    }
}

#[test]
fn empty_axes_keep_their_positions() {
    for shape in [
        Vector(0),
        Matrix {
            rows: 0,
            columns: 5,
        },
        Matrix {
            rows: 2,
            columns: 0,
        },
    ] {
        let mut bytes = Vec::new();
        write(&mut bytes, DType::F32, shape, &[]).unwrap();
        assert_eq!(read(&bytes[..], 128, 0).unwrap().shape, shape);
    }
}

#[test]
fn reject_malformed_or_unsupported_headers() {
    let dict = "{'descr':'|u1','shape':(1,),'fortran_order':False}";
    let valid = file(1, dict, &[9]);
    assert!(load(&valid).is_ok());
    for (start, replacement) in [
        (0, 0),
        (6, 4),
        (7, 1),
        (8, valid[8] - 1),
        (10, 0xff),
        (valid.len() - 2, b' '),
    ] {
        let mut bytes = valid.clone();
        bytes[start] = replacement;
        assert!(load(&bytes).is_err());
    }
    for (from, to) in [
        ("'|u1'", "'|O'"),
        ("'|u1'", "'<f2'"),
        ("'|u1'", "'=f8'"),
        ("'|u1'", "'|i2'"),
        ("'|u1'", "[('field','|u1')]"),
        ("(1,)", "()"),
        ("(1,)", "(1)"),
        ("(1,)", "(1,1,1)"),
        ("(1,)", "(-1,)"),
        ("(1,)", "(01,)"),
        ("(1,)", "(1+0,)"),
        ("(1,)", "(18446744073709551616,)"),
        ("(1,)", "(2,)"),
        ("'shape':(1,)", "'descr':'|u1'"),
        ("shape", "unknown"),
        ("False", "0"),
        ("False", "false"),
        ("False", "False, 'extra':2"),
        ("}", "} trailing"),
        ("}", ""),
        ("'descr'", "descr"),
    ] {
        let bad = file(1, &dict.replace(from, to), &[9]);
        assert!(load(&bad).is_err(), "{to}");
    }
    let oversized = b"\x93NUMPY\x02\x00\xff\xff\xff\xff";
    assert!(
        load(oversized)
            .unwrap_err()
            .to_string()
            .contains("too long")
    );
}

#[test]
fn reject_overflow_budget_and_wrong_lengths_before_publishing() {
    for shape in [
        "(0,2000000001)",
        "(2000000000,2000000000)",
        "(250000001,)",
        "(4294967296,)",
        "(18446744073709551616,)",
    ] {
        let dict = format!("{{'descr':'<f8','shape':{shape},'fortran_order':False}}");
        assert!(
            load(&file(1, &dict, &[]))
                .unwrap_err()
                .to_string()
                .contains("memory limit")
        );
    }
    let mut bytes = Vec::new();
    write(&mut bytes, DType::U32, Vector(2), &[1; 8]).unwrap();
    let size = bytes.len() as u64;
    assert!(read(&bytes[..], size, 7).is_err());
    assert!(read(&bytes[..], size - 1, 8).is_err());
    assert!(read(&bytes[..], size + 1, 8).is_err());
    for end in 0..bytes.len() {
        assert!(
            read(&bytes[..end], size, 8).is_err(),
            "prefix of {end} bytes"
        );
    }
    bytes.push(0);
    assert!(read(&bytes[..], size, 8).is_err());
    let mut decoder = Decoder::new(&bytes[..], size, 8).unwrap();
    decoder.write_all(&[1; 8]).unwrap();
    assert!(decoder.write_all(&[2]).is_err());
    assert!(decoder.finish().is_err());
    let mut output = Vec::new();
    for shape in [Vector(1), Vector(usize::MAX)] {
        assert!(write(&mut output, DType::Complex128, shape, &[]).is_err());
        assert!(output.is_empty());
    }
}

#[test]
fn bounded_writes_and_short_reads() {
    struct Writer(Vec<u8>);
    impl Write for Writer {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            assert!(data.len() <= 64 * 1024);
            self.0.write(&data[..data.len().min(1023)])
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct Reader<'a>(&'a [u8]);
    impl Read for Reader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(7);
            self.0.read(&mut buf[..n])
        }
    }
    let mut output = Writer(Vec::new());
    let samples = vec![123; 2 * 1024 * 1024];
    write(&mut output, DType::U16, Vector(samples.len() / 2), &samples).unwrap();
    let decoded = read(Reader(&output.0), output.0.len() as u64, samples.len()).unwrap();
    assert_eq!(decoded.data, samples);
}
