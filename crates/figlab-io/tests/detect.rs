//! Automatic detection against the shared instrument fixtures (spec.md 10.1).

use figlab_io::ImportError;
use figlab_io::detect::{ColumnData, Decimal, Separator, Table, detect_table};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn every_import_fixture_matches_its_expected_result() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/import");
    let mut checked = 0;
    for entry in fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        let Some(name) = path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_suffix(".expected.json")
        else {
            continue;
        };
        let mut expected: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        expected.as_object_mut().unwrap().remove("doc");
        expected.as_object_mut().unwrap().remove("$schema");
        let table = detect_table(&fs::read(root.join(name)).unwrap(), name).unwrap();
        let settings = table.settings;
        let columns: Vec<_> = table
            .columns
            .iter()
            .map(|col| {
                let (name, count, missing) = match &col.data {
                    ColumnData::Number(v) => {
                        ("number", v.len(), v.iter().filter(|n| n.is_nan()).count())
                    }
                    ColumnData::DateTime(v) => {
                        ("datetime", v.len(), v.iter().filter(|n| n.is_nan()).count())
                    }
                    ColumnData::Text(v) => {
                        ("string", v.len(), v.iter().filter(|s| s.is_none()).count())
                    }
                };
                assert_eq!(count, table.rows);
                assert_eq!(missing, col.missing);
                json!({"label": col.label, "unit": col.unit, "type": name, "missing": col.missing})
            })
            .collect();
        assert_eq!(table.metadata.len(), settings.skip);
        assert_eq!(
            json!({
                "encoding": settings.encoding.as_str(),
                "bom": settings.bom,
                "sep": settings.sep.as_str(),
                "decimal": settings.decimal.as_str(),
                "comment": settings.comment,
                "skip": settings.skip,
                "header": settings.header,
                "columns": columns,
                "rows": table.rows,
            }),
            expected,
            "{name}"
        );
        checked += 1;
    }
    assert!(checked >= 13);
}

fn read(input: &str) -> Table {
    detect_table(input.as_bytes(), "example").unwrap()
}

fn numbers(table: &Table, column: usize) -> &[f64] {
    let ColumnData::Number(data) = &table.columns[column].data else {
        panic!("expected numbers")
    };
    data
}

#[test]
fn short_tables_and_missing_markers() {
    let table = read("1,2");
    assert_eq!(table.settings.header, 0);
    assert_eq!(numbers(&table, 0), &[1.0]);
    let table = read("x,y\n-0,1.5");
    assert_eq!(table.settings.header, 1);
    assert!(numbers(&table, 0)[0].is_sign_negative());
    assert_eq!(numbers(&table, 1), &[1.5]);

    let table = read("0,NA\n1,NaN\n2,nan\n3,-\n4,N/A\n5,\"\"");
    assert_eq!(table.columns[1].missing, 6);
    assert_eq!(numbers(&table, 0), &[0., 1., 2., 3., 4., 5.]);
    assert!(numbers(&table, 1).iter().all(|n| n.is_nan()));
}

#[test]
fn metadata_blanks_and_comments_do_not_shift_the_table() {
    let table = read("note\n # skip\n\nx;y\ns;V\n1,5;2e2\n\n% mid\n2,5;-3,5\n; end\n");
    assert_eq!(table.metadata, ["note", ""]);
    assert_eq!(table.settings.comment.as_deref(), Some("#"));
    assert_eq!(table.settings.header, 2);
    assert_eq!(table.settings.decimal, Decimal::Comma);
    assert_eq!(numbers(&table, 0), &[1.5, 2.5]);
    assert_eq!(numbers(&table, 1), &[200., -3.5]);
}

#[test]
fn tab_wins_a_tie_and_a_decimal_point_rules_out_a_decimal_comma() {
    let table = read("x\ty\n1\t2\n3\t4");
    assert_eq!(table.settings.sep, Separator::Tab);
    let table = read("x;y\n1.2;1,2\n2.3;2,3");
    assert_eq!(table.settings.sep, Separator::Semicolon);
    assert_eq!(table.settings.decimal, Decimal::Point);
    assert_eq!(numbers(&table, 0), &[1.2, 2.3]);
    assert!(matches!(&table.columns[1].data, ColumnData::Text(_)));
}

#[test]
fn tab_delimiters_keep_rows_of_missing_samples() {
    let table = read("x\ty\n1\t2\n\t\n \n3\t4\n \t \r\n");
    assert_eq!(table.settings.sep, Separator::Tab);
    assert_eq!(table.settings.header, 1);
    assert_eq!(table.rows, 4);
    for i in 0..2 {
        assert_eq!(table.columns[i].missing, 2);
        let values = numbers(&table, i);
        assert!(values[1].is_nan() && values[3].is_nan());
        assert_eq!(values[2], 3.0 + i as f64);
    }
    let table = read("\t\t\n1\t2\t3");
    assert_eq!(table.columns.len(), 3);
    assert_eq!(table.rows, 2);
    assert_eq!(table.settings.header, 0);
    assert!(numbers(&table, 2)[0].is_nan());
    let table = read("x,y\n1,2\n\t\n3,4");
    assert_eq!(table.settings.sep, Separator::Comma);
    assert_eq!(table.rows, 2);
}

#[test]
fn trailing_tabs_do_not_replace_csv_data_with_an_empty_table() {
    for input in ["1,2\n\t", "x,y\n1,2\n\t\n\t", "1,2\n\t\n\t\n\t"] {
        let table = read(input);
        assert_eq!(table.settings.sep, Separator::Comma);
        assert_eq!(table.settings.skip, 0);
        assert_eq!(numbers(&table, 0), &[1.0]);
        assert_eq!(numbers(&table, 1), &[2.0]);
    }
}

#[test]
fn metadata_with_a_delimiter_can_precede_a_table() {
    let table = read("instrument,XR\nrun info\n1,2\n3,4");
    assert_eq!(table.metadata, ["instrument,XR", "run info"]);
    assert_eq!(numbers(&table, 0), &[1., 3.]);
    let table = read("instrument,123\nrun info\nname,value\nA,1\nB,2");
    assert_eq!(table.metadata, ["instrument,123", "run info"]);
    assert_eq!(table.columns[0].label.as_deref(), Some("name"));
}

#[test]
fn quote_pairs_keep_delimiters_spaces_and_doubled_quotes() {
    let table = read("\"material, label\",value\n\"A, B\",3\n\" C \"\"D\"\" \",4\n,5\nE,6");
    assert_eq!(table.columns[0].label.as_deref(), Some("material, label"));
    let ColumnData::Text(text) = &table.columns[0].data else {
        panic!("expected text")
    };
    assert_eq!(
        text,
        &[
            Some("A, B".into()),
            Some(" C \"D\" ".into()),
            None,
            Some("E".into())
        ]
    );
    assert_eq!(table.columns[0].missing, 1);
    assert_eq!(numbers(&table, 1), &[3., 4., 5., 6.]);
}

#[test]
fn calendar_seconds_are_exact_and_missing_samples_keep_their_position() {
    let table = read(
        "time,value\n1969-12-31T23:59:59,1\n1970-01-01T00:00:00,2\n-,3\n2000-02-29T12:00:00,4",
    );
    let ColumnData::DateTime(seconds) = &table.columns[0].data else {
        panic!("expected date-time")
    };
    assert_eq!(&seconds[..2], &[-1., 0.]);
    assert!(seconds[2].is_nan());
    assert_eq!(seconds[3], 951_825_600.);
    assert_eq!(table.columns[0].missing, 1);
}

#[test]
fn a_single_space_and_t_give_the_same_calendar_seconds_in_one_field() {
    for (delimiter, sep) in [
        (",", Separator::Comma),
        ("\t", Separator::Tab),
        (";", Separator::Semicolon),
        (" ", Separator::Whitespace),
    ] {
        let quote = if sep == Separator::Whitespace {
            "\""
        } else {
            ""
        };
        let table = read(&format!(
            "time{delimiter}value\n\
             {quote}1969-12-31 23:59:59{quote}{delimiter}1\n\
             1970-01-01T00:00:00{delimiter}2\n\
             \"2000-02-29 12:00:00\"{delimiter}3"
        ));
        assert_eq!(table.settings.sep, sep);
        assert_eq!(table.settings.header, 1);
        let ColumnData::DateTime(seconds) = &table.columns[0].data else {
            panic!("expected date-time for {sep:?}")
        };
        assert_eq!(seconds, &[-1., 0., 951_825_600.]);
    }
}

#[test]
fn unquoted_whitespace_keeps_date_and_time_in_separate_columns() {
    let table = read("date time value\n1970-01-01 00:00:00 1\n1970-01-01 00:00:01 2");
    assert_eq!(table.settings.sep, Separator::Whitespace);
    assert_eq!(table.columns.len(), 3);
    for (column, expected) in table.columns.iter().zip(["1970-01-01", "00:00:00"]) {
        let ColumnData::Text(text) = &column.data else {
            panic!("expected text")
        };
        assert_eq!(text[0].as_deref(), Some(expected));
    }
    assert_eq!(numbers(&table, 2), &[1., 2.]);
}

fn rejects(bytes: &[u8]) {
    let error = detect_table(bytes, "broken").unwrap_err();
    assert_eq!(error.code(), "E5007");
    assert!(
        matches!(error, ImportError::File { file, reason } if file == "broken" && !reason.is_empty())
    );
}

#[test]
fn malformed_input_is_not_silently_truncated_or_repaired() {
    for bytes in [
        b"".as_slice(),
        b"# comments\n \n; only",
        b"x\n1\n2",
        b"\xef\xbb\xbf\x82\xa0,1",
        b"x,y\n1,\x82",
        b"x,y\n1,2\n3,4,5",
        b"x,y\n1,2,3\n4,5",
        b"x;y\n1,1;2,2\n3;4;5",
        b"x,y\n1,\"2\n3,4",
        b"x,y\n\"1,2\n3,4",
        b"x,y\n\"1\"bad,2\n3,4",
        b"1,2\n3\n4,5",
        b"name,value\nA,1\nB\nC,3",
        b"date,value\n1970-01-01T00:00:00,1\n1970-01-02T00:00:00\n1970-01-03T00:00:00,3",
        b"date,name\n1970-01-01T00:00:00,A\n1970-01-02T00:00:00\n1970-01-03T00:00:00,C",
        b"x,y\n1,2\n3\n4,5",
        b"x,y\n1,2\n3,\"4",
        b"x,y\n1,2\n3,\"4\"5",
        b"x,y\n1,2\n3,4\n5,6\n7,error",
        b"x,y\n1,2\n3,4\n5,6\n7,1e999",
    ] {
        rejects(bytes);
    }
    for invalid in [
        "1900-02-29T00:00:00",
        "2026-13-01T00:00:00",
        "2000-02-29T24:00:00",
        "2000-01-01T10:60:00",
        "2000-01-01T10:59:60",
        "1900-02-29 00:00:00",
        "2000-02-29 24:00:00",
        "2000-02-29  12:00:00",
        "2000-02-29\t12:00:00",
        "2000-02-29 12:00:00Z",
    ] {
        let text = "2026-01-01T00:00:00,1\n".repeat(4) + invalid + ",2";
        rejects(text.as_bytes());
    }
}

#[test]
fn a_two_word_preamble_does_not_split_a_csv_timestamp() {
    for header in ["", "date time,state,value\n"] {
        let table = read(&format!(
            "Device: X1\n{header}2024-02-29 23:59:59,on,1\n2024-03-01 00:00:00,off,2\n"
        ));
        assert_eq!(table.settings.sep, Separator::Comma);
        assert_eq!(table.metadata, ["Device: X1"]);
        assert_eq!(table.rows, 2);
        assert!(matches!(table.columns[0].data, ColumnData::DateTime(_)));
    }
    let table = read("time,value\n1969-12-31 23:59:59,1\nNA,2\n1970-01-01 00:00:00,3");
    let ColumnData::DateTime(values) = &table.columns[0].data else {
        panic!("expected date-time")
    };
    assert_eq!(table.columns[0].missing, 1);
    assert_eq!(values[0], -1.);
    assert!(values[1].is_nan());
    assert_eq!(values[2], 0.);
}

#[test]
fn prefer_intact_timestamps_but_do_not_promote_a_footer() {
    for (device, sep, token) in [
        ("Device X1", Separator::Semicolon, ";"),
        ("Device type X1", Separator::Tab, "\t"),
    ] {
        let table = read(&format!(
            "{device}\n2024-02-29 23:59:59{token}1\n2024-03-01 00:00:00{token}2"
        ));
        assert_eq!(table.settings.sep, sep);
        assert_eq!(table.rows, 2);
        assert!(matches!(table.columns[0].data, ColumnData::DateTime(_)));
    }
    rejects(b"0 1\n1 2\n2 3\n3 4\n4 5\nSaved,2024-03-01 00:00:00");
}
