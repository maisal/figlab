//! Numeric CSV must give the same table at any chunk boundary.

use figlab_io::detect::{ColumnData, NumericStream, Table, detect_table};

fn compare(actual: Table, expected: &Table) {
    assert_eq!(actual.settings, expected.settings);
    assert_eq!(actual.metadata, expected.metadata);
    assert_eq!(actual.rows, expected.rows);
    assert_eq!(actual.columns.len(), expected.columns.len());
    for (a, b) in actual.columns.iter().zip(&expected.columns) {
        assert_eq!(a.label, b.label);
        assert_eq!(a.unit, b.unit);
        assert_eq!(a.missing, b.missing);
        let (ColumnData::Number(values), ColumnData::Number(reference)) = (&a.data, &b.data) else {
            panic!("expected two numeric columns");
        };
        assert_eq!(values.len(), expected.rows);
        assert_eq!(values.len(), reference.len());
        for (value, sample) in values.iter().zip(reference) {
            assert_eq!(value.to_bits(), sample.to_bits());
        }
    }
}

#[test]
fn matches_full_detection_in_small_and_large_chunks() {
    for bytes in [
        include_bytes!("../../../tests/import/simple.csv").as_slice(),
        include_bytes!("../../../tests/import/utf8_bom.csv"),
        include_bytes!("../../../tests/import/crlf.csv"),
        include_bytes!("../../../tests/import/missing_values.csv"),
        "\u{feff}θ,signal,extra\r\n-0,NaN,nan\r\n\r\n.1,NA,\n2e-3,-,N/A\n3,+inf,-inf".as_bytes(),
        b"x,y\n,",
        b"a, b\n1, 2\n3, 4\n",
        b"x,y\n1,\t2\n3,\t4\n",
        b"x,y\n1,2\r",
    ] {
        let expected = detect_table(bytes, "example").unwrap();
        for size in [1, 2, 3, 7, 128, bytes.len()] {
            let mut input = NumericStream::new(bytes.len());
            for chunk in bytes.chunks(size) {
                assert!(input.push(&[]));
                assert!(input.push(chunk));
            }
            compare(input.finish().unwrap(), &expected);
        }
    }
}

#[test]
fn fallback_is_final_even_after_many_successful_rows() {
    let header = b"time,signal\n";
    let block = b"1,2\n".repeat(4096);
    let bad = b"2,wrong\n";
    let mut input = NumericStream::new(header.len() + 16 * block.len() + bad.len());
    assert!(input.push(header));
    for _ in 0..16 {
        assert!(input.push(&block));
    }
    assert!(!input.push(bad));
    assert!(!input.push(&[]));
    assert!(!input.push(b"time,signal\n1,2\n"));
    assert!(input.finish().is_none());
}

#[test]
fn request_full_detection_for_other_formats_and_bad_rows() {
    for bytes in [
        b"".as_slice(),
        b"x\n1\n",
        b"x,y\n",
        b"1,2\n3,4",
        b"NaN,-\n3,4",
        b"x,y\nK,s\n1,2",
        b"x;y\n1;2\n",
        b"x,\ty\n1,\t2",
        b"\"x\",y\n1,2",
        b"  #x,y\n1,2",
        b"t,v\n1,2\n% more\n3,4",
        b"t,v\n1,2\n3,,",
        b"t,v\n1,2\n3",
        b"t,v\n1,2\n3,4,5",
        b"t,v\n1,2\n3,\xff",
        b"t,v\n1,2\n3,\"4",
        b"t,v\n1,2\n3,1e9999",
    ] {
        let mut input = NumericStream::new(bytes.len());
        for part in bytes.chunks(2) {
            if !input.push(part) {
                break;
            }
        }
        assert!(input.finish().is_none(), "{bytes:?}");
    }
}

#[test]
fn never_commit_a_different_byte_count() {
    let bytes = b"x,y\n1,2\n";
    let mut short = NumericStream::new(bytes.len() + 1);
    assert!(short.push(bytes));
    assert!(short.finish().is_none());
    let mut long = NumericStream::new(bytes.len());
    assert!(long.push(bytes));
    assert!(!long.push(b"\n"));
    assert!(long.finish().is_none());
    let mut huge = NumericStream::new(usize::MAX);
    assert!(!huge.push(bytes));
    assert!(huge.finish().is_none());
}

#[test]
fn bound_unfinished_records_independently_of_chunk_size() {
    let header = b"x,y\n";
    let limit = 64 * 1024;
    let row = format!("1,{}2", " ".repeat(limit - 3));
    let mut exact = NumericStream::new(header.len() + limit);
    assert!(exact.push(header));
    for byte in row.as_bytes().chunks(1) {
        assert!(exact.push(byte));
    }
    assert_eq!(exact.finish().unwrap().rows, 1);
    for size in [1, limit, limit + 2] {
        let mut input = NumericStream::new(header.len() + limit + 2);
        assert!(input.push(header));
        let over = format!("{row}3\n");
        assert!(!over.as_bytes().chunks(size).all(|part| input.push(part)));
        assert!(input.finish().is_none());
    }
}

#[test]
fn streaming_and_fallback_observe_the_live_worker_budget() {
    use figlab_io::detect::{Overrides, detect_with_budget};
    let bytes = b"x,y\n1,2\n";
    let mut stream = NumericStream::with_budget(bytes.len(), 600);
    assert!(stream.push(&bytes[..4]));
    assert!(!stream.push(&bytes[4..]));
    assert!(stream.finish().is_none());
    assert!(detect_with_budget(bytes, "a.csv", &Overrides::default(), 600).is_err());
    let mut stream = NumericStream::with_budget(bytes.len(), 640);
    assert!(stream.push(bytes));
    assert!(stream.finish().is_some());
    assert!(detect_with_budget(bytes, "a.csv", &Overrides::default(), 640).is_ok());
}
