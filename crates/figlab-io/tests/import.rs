//! The M2 subset of the shared import fixtures (spec.md Section 10).
use figlab_core::array::NumericArray;
use figlab_core::names::NameError;
use figlab_core::store::{
    OnConflict::{Reject, Replace},
    Store,
};
use figlab_io::{FileMetadata, ImportError, import_csv};
use serde_json::Value;
use std::io::{self, Read};

fn metadata(name: &str) -> FileMetadata<'_> {
    FileMetadata {
        name,
        modified_ms: 1_700_000_123_456,
    }
}

fn fixture(name: &str, bytes: &[u8], expected: &str) -> Store {
    let expected: Value = serde_json::from_str(expected).unwrap();
    let mut store = Store::default();
    let imported = import_csv(&mut store, bytes, metadata(name), Reject).unwrap();
    assert_eq!(expected["rows"], imported.rows);
    assert_eq!(expected["bom"], imported.bom);
    assert_eq!(expected["encoding"], "utf8");
    assert_eq!(expected["sep"], "comma");
    assert_eq!(expected["decimal"], "point");
    assert_eq!(expected["skip"], 0);
    assert_eq!(expected["header"], 1);
    assert!(expected["comment"].is_null());
    let columns = expected["columns"].as_array().unwrap();
    assert_eq!(columns.len(), imported.columns.len());
    for (column, label) in columns.iter().zip(&imported.columns) {
        assert_eq!(column["label"], *label);
        assert_eq!(column["type"], "number");
        let array = store.array(label).unwrap().array;
        assert_eq!(array.len(), imported.rows);
        assert_eq!(
            column["missing"],
            array.values().iter().filter(|v| v.is_nan()).count()
        );
        assert!(column["unit"].is_null());
        assert!(array.data_unit.is_empty());
        assert!(array.coordinates().is_none());
        assert_eq!(
            *array.note,
            format!(
                "file=\"{name}\" modified_ms=1700000123456 format=csv layout=columns encoding=utf8 \
             bom={} sep=comma decimal=point header=1 skip=0 comment=none missing=default",
                imported.bom
            )
        );
    }
    store
}

macro_rules! check {
    ($file:literal) => {
        fixture(
            $file,
            include_bytes!(concat!("../../../tests/import/", $file)),
            include_str!(concat!("../../../tests/import/", $file, ".expected.json")),
        )
    };
}

#[test]
fn simple_and_crlf() {
    let simple = check!("simple.csv");
    let intensity = simple.array("intensity").unwrap().array;
    assert_eq!(intensity.len(), 51);
    assert_eq!(intensity.values()[25], 50.510);
    let crlf = check!("crlf.csv");
    assert_eq!(crlf.array("x").unwrap().array.len(), 15);
    assert_eq!(crlf.array("y").unwrap().array.values()[0], -0.070);
}

#[test]
fn m2_example() {
    let store = check!("utf8_bom.csv");
    let time = store.array("time").unwrap().array;
    let time = time.values();
    let signal = store.array("signal").unwrap().array;
    let signal = signal.values();
    assert_eq!(time.len(), 20);
    assert_eq!((time[0], signal[0]), (0.0, -0.0055));
    assert_eq!((time[15], signal[15]), (1.5, 1.0048));
    assert!(signal.iter().all(|v| *v <= signal[15]));
    assert_eq!((time[19], signal[19]), (1.9, 0.9620));
}

#[test]
fn missing_samples_keep_their_indices() {
    let store = check!("missing_values.csv");
    let values = store.array("value").unwrap().array;
    let values = values.values();
    assert_eq!(values.len(), 24);
    for i in [5, 11, 17, 23] {
        assert!(values[i].is_nan());
    }
}

#[test]
fn bom_split_across_reads_and_quoted_fields() {
    let mut store = Store::default();
    let bytes = b"\xef"
        .as_slice()
        .chain(b"\xbb\xbf\"z\",a\r\n\"-0\",\"N/A\"\r\n 1e2 ,nan\r\n+inf,-inf".as_slice());
    let result = import_csv(&mut store, bytes, metadata("split.csv"), Reject).unwrap();
    assert!(result.bom);
    assert_eq!(result.columns, ["z", "a"]);
    let z = store.array("z").unwrap().array;
    let z = z.values();
    assert!(z[0].is_sign_negative());
    assert_eq!(z, &[-0.0, 100.0, f64::INFINITY]);
    let a = store.array("a").unwrap().array;
    let a = a.values();
    assert!(a[0].is_nan() && a[1].is_nan());
    assert_eq!(a[2], f64::NEG_INFINITY);
}

#[test]
fn malformed_csv_never_replaces_a_column() {
    let mut store = Store::default();
    store
        .insert_array("x", NumericArray::new(vec![9.0]), Reject)
        .unwrap();
    for bytes in [
        b"".as_slice(),
        b"x,y\n",
        b"x,\n1,2",
        b"x,root.y\n1,2",
        b"x,y\n1,2,3",
        b"x,y\n1,2\n3",
        b"x,y\n1,2\n3,4,5",
        b"x,y\n1,2\n3,4e9999",
        b"x,y\n1,2\n3,bad",
        b"x,y\n1,2\n3,\"4",
        b"x,y\n1,2\n3,\"4\"5",
        b"x,y\n1,2\n3,\xff",
        b"x,\xfe\n1,2",
        include_bytes!("../../../tests/import/shift_jis.csv"),
    ] {
        let error = import_csv(&mut store, bytes, metadata("bad.csv"), Replace).unwrap_err();
        assert_eq!(error.code(), "E5007", "{bytes:?}");
        assert!(
            matches!(error, ImportError::File { file, reason } if file == "bad.csv" && !reason.is_empty())
        );
        assert_eq!(store.array("x").unwrap().array.values(), &[9.0]);
        assert!(store.array("y").is_err());
    }
}

#[test]
fn read_failure_after_a_complete_row_is_an_error() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read interrupted"))
        }
    }
    let input = b"x,y\n1,2\n".as_slice().chain(Broken);
    let mut store = Store::default();
    let error = import_csv(&mut store, input, metadata("short.csv"), Reject).unwrap_err();
    assert_eq!(error.code(), "E5007");
    assert!(store.array("x").is_err());
    assert!(store.array("y").is_err());
}

#[test]
fn later_collision_is_atomic_and_replace_is_explicit() {
    let mut store = Store::default();
    store.create_folder("data", Reject).unwrap();
    store.change_folder("data").unwrap();
    store
        .insert_array("y", NumericArray::new(vec![9.0]), Reject)
        .unwrap();
    let bytes = b"x,y\n1,2".as_slice();
    let file = metadata("new.csv");
    let error = import_csv(&mut store, bytes, file, Reject).unwrap_err();
    assert_eq!(error.code(), "E3008");
    assert_eq!(
        error,
        ImportError::Name(NameError::Duplicate("root.data.y".into()))
    );
    assert!(store.array("x").is_err());
    assert_eq!(store.array("y").unwrap().array.values(), &[9.0]);
    import_csv(&mut store, bytes, file, Replace).unwrap();
    assert_eq!(store.array("root.data.x").unwrap().array.values(), &[1.0]);
    assert_eq!(store.array("y").unwrap().array.values(), &[2.0]);
    assert!(store.array("root.x").is_err());
}

#[test]
fn duplicate_headers_fail_even_with_replace() {
    for (input, code) in [("x,y,y\n1,2,3", "E3008"), ("x,y,Y\n1,2,3", "E3003")] {
        let mut store = Store::default();
        let error =
            import_csv(&mut store, input.as_bytes(), metadata("bad.csv"), Replace).unwrap_err();
        assert_eq!(error.code(), code);
        assert!(store.array("x").is_err());
        assert!(store.array("y").is_err());
    }
}

#[test]
fn one_column_distinguishes_blank_lines_and_empty_fields() {
    let mut store = Store::default();
    let input = b"x\n1\n\n\"\"\n3\n \n".as_slice();
    let result = import_csv(&mut store, input, metadata("cafe\u{301}\"\\.csv"), Reject).unwrap();
    assert_eq!(result.rows, 4);
    let x = store.array("x").unwrap().array;
    assert!(x.note.starts_with("file=\"cafe\u{301}\\\"\\\\.csv\" "));
    assert_eq!(x.values()[0], 1.);
    assert!(x.values()[1].is_nan());
    assert_eq!(x.values()[2], 3.);
    assert!(x.values()[3].is_nan());
}

#[test]
fn header_failures_do_not_publish_the_first_column() {
    let mut store = Store::default();
    store.create_folder("data", Reject).unwrap();
    for (label, code) in [
        ("fit", "E3004"),
        ("data", "E3002"),
        (&"a".repeat(256), "E5007"),
        (" y", "E5007"),
    ] {
        let bytes = format!("x,{label}\n1,2");
        assert_eq!(
            import_csv(&mut store, bytes.as_bytes(), metadata("input.csv"), Replace)
                .unwrap_err()
                .code(),
            code
        );
        assert!(store.array("x").is_err());
    }
}
