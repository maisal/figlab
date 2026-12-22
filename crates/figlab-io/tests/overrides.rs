//! Partial import overrides for the text-table reader.

use figlab_io::{
    ImportError,
    detect::{ColumnData, Decimal, Encoding, Overrides, Separator, detect_table_with},
};

#[test]
fn empty_settings_are_the_same_as_automatic_detection() {
    let bytes = b"# note\nx,y\n1,2\n3,NA";
    let table = detect_table_with(bytes, "a", &Overrides::default()).unwrap();
    assert_eq!(table.settings.header, 1);
    assert_eq!(table.settings.comment.as_deref(), Some("#"));
    assert_eq!(table.columns[1].missing, 1);
}

#[test]
fn custom_comments_and_exact_skip_leave_other_choices_automatic() {
    let options = Overrides {
        comment: Some("//".into()),
        skip: Some(2),
        ..Overrides::default()
    };
    let bytes = b" // ignored\n#kept\n\nx;y\n// comment\n1,5;2\n3;4";
    let table = detect_table_with(bytes, "a", &options).unwrap();
    assert_eq!(table.metadata, ["#kept", ""]);
    assert_eq!(table.settings.comment.as_deref(), Some("//"));
    assert_eq!(table.settings.skip, 2);
    assert_eq!(table.settings.header, 1);
    assert_eq!(table.settings.sep, Separator::Semicolon);
    assert_eq!(table.settings.decimal, Decimal::Comma);
    assert_eq!(table.rows, 2);
    for skip in [0, 9, usize::MAX] {
        assert!(
            detect_table_with(
                bytes,
                "a",
                &Overrides {
                    skip: Some(skip),
                    comment: Some("//".into()),
                    ..Overrides::default()
                }
            )
            .is_err()
        );
    }
}

#[test]
fn disabled_comments_and_replaced_markers_preserve_text() {
    let mut options = Overrides {
        comment: Some(String::new()),
        missing: Some(["X".into()].into()),
        header: Some(0),
        ..Overrides::default()
    };
    let bytes = b"#data,1\nNA, X \nNaN,\n";
    let table = detect_table_with(bytes, "a", &options).unwrap();
    assert_eq!(table.rows, 3);
    assert_eq!(table.settings.comment.as_deref(), Some(""));
    let ColumnData::Text(values) = &table.columns[0].data else {
        panic!()
    };
    assert_eq!(
        values,
        &[Some("#data".into()), Some("NA".into()), Some("NaN".into())]
    );
    assert_eq!(table.columns[1].missing, 2);
    options.missing = Some(Default::default());
    let table = detect_table_with(bytes, "a", &options).unwrap();
    assert_eq!(table.columns[1].missing, 1);
}

#[test]
fn explicit_units_preserve_numeric_labels_and_leave_data() {
    let mut options = Overrides {
        header: Some(2),
        sep: Some(Separator::Whitespace),
        ..Overrides::default()
    };
    let bytes = b"1  2\nm  s\n3  4";
    let table = detect_table_with(bytes, "a", &options).unwrap();
    assert_eq!(table.rows, 1);
    assert_eq!(table.columns[0].label.as_deref(), Some("1"));
    assert_eq!(table.columns[0].unit.as_deref(), Some("m"));
    assert!(detect_table_with(b"x y\nm s", "a", &options).is_err());
    options.header = Some(3);
    assert!(detect_table_with(bytes, "a", &options).is_err());
}

#[test]
fn forced_encoding_is_strict() {
    let mut options = Overrides {
        encoding: Some(Encoding::Utf8),
        ..Overrides::default()
    };
    let sjis = b"\x82\xa0,y\n1,2";
    assert!(detect_table_with(sjis, "a", &options).is_err());
    options.encoding = Some(Encoding::ShiftJis);
    let invalid = detect_table_with(b"\xc3\x81,y\n1,2", "a", &options).unwrap_err();
    assert!(matches!(invalid, ImportError::File { reason, .. } if reason == "invalid Shift_JIS"));
    let table = detect_table_with(sjis, "a", &options).unwrap();
    assert_eq!(table.columns[0].label.as_deref(), Some("\u{3042}"));
    assert!(detect_table_with(b"\xef\xbb\xbfx,y\n1,2", "a", &options).is_err());
}

#[test]
fn impossible_field_and_decimal_choices_fail() {
    let mut options = Overrides {
        decimal: Some(Decimal::Comma),
        ..Overrides::default()
    };
    let bytes = b"1,5;2,4\n3,5;4,4";
    let table = detect_table_with(bytes, "a", &options).unwrap();
    assert_eq!(table.settings.sep, Separator::Semicolon);
    let ColumnData::Number(numbers) = &table.columns[0].data else {
        panic!()
    };
    assert_eq!(numbers, &[1.5, 3.5]);
    let dots = detect_table_with(b"1.5;2\n3.5;4", "a", &options).unwrap();
    assert!(matches!(dots.columns[0].data, ColumnData::Text(_)));
    for sep in [Separator::Comma, Separator::Tab] {
        options.sep = Some(sep);
        assert!(detect_table_with(bytes, "a", &options).is_err());
    }
}

#[test]
fn require_one_distinct_valid_name_per_column() {
    let bytes = b"a,a\n1,2";
    let read = |names: &[&str]| {
        detect_table_with(
            bytes,
            "a",
            &Overrides {
                names: Some(names.iter().map(|s| s.to_string()).collect()),
                ..Overrides::default()
            },
        )
    };
    assert_eq!(
        read(&["x", "y"]).unwrap().columns[1].label.as_deref(),
        Some("a")
    );
    assert!(matches!(read(&["x"]), Err(ImportError::File { .. })));
    for (name, code) in [
        ("x", "E3008"),
        ("X", "E3003"),
        ("fit", "E3004"),
        ("1a", "E5006"),
    ] {
        assert!(matches!(read(&["x", name]), Err(ImportError::Name(e)) if e.code() == code));
    }
}
