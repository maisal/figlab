//! Replay must survive formatting. Reject impossible option sets before a
//! command reaches the graph or a source is opened.

use figlab_lang::{
    checker::{check_arguments, check_commands},
    parser::{FileKind, StatementKind, format, parse},
};

#[test]
fn replay_examples_are_valid_and_round_trip() {
    macro_rules! replay {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../../tests/lang/syntax/accept/m4-replay-",
                $name,
                ".figc"
            ))
            .as_slice()
        };
    }
    for source in [
        replay!("import"),
        replay!("bars"),
        replay!("time"),
        replay!("fit"),
        replay!("view"),
        replay!("paste"),
    ] {
        let canonical = format(FileKind::Command, source).unwrap();
        assert_eq!(canonical.as_bytes(), source);
        assert_eq!(
            format(FileKind::Command, canonical.as_bytes()).unwrap(),
            canonical
        );
        for bytes in [source, canonical.as_bytes()] {
            let file = parse(FileKind::Command, bytes);
            assert!(file.errors.is_empty());
            assert_eq!(check_commands(&file), [], "{canonical}");
            let project = figlab_lang::checker::semantic::Project::default();
            assert_eq!(
                figlab_lang::checker::semantic::check(&file, Some(&project)),
                [],
                "{canonical}"
            );
        }
    }
}

#[test]
fn exact_log_limits_are_not_converted_to_data_units() {
    let input = b"axis g both xscale=log yscale=linear xlimits=0..1e-18 ylimits=-1..2 hidden=[]\n";
    let formatted = format(FileKind::Command, input).unwrap();
    assert!(formatted.contains("xlimits=0..1e-18"), "{formatted}");
    assert_eq!(
        check_commands(&parse(FileKind::Command, formatted.as_bytes())),
        []
    );
}

fn reject(source: &str, code: &str, marker: &str) {
    let file = parse(FileKind::Command, source.as_bytes());
    assert_eq!(file.errors, [], "{source}");
    let StatementKind::Command {
        name,
        args,
        options,
    } = &file.statements[0].kind
    else {
        panic!("expected one command")
    };
    let errors = check_commands(&file);
    let first = check_arguments(&file, *name, args, options)
        .err()
        .expect("invalid option combination");
    assert_eq!(errors, [first], "{source}");
    let (prefix, _) = source.rsplit_once(marker).unwrap();
    let line = prefix.matches('\n').count() + 1;
    let column = prefix.rsplit('\n').next().unwrap().chars().count() + 1;
    assert_eq!(
        (errors[0].code, errors[0].at.line, errors[0].at.column),
        (code, line, column),
        "{source}"
    );
}

#[test]
fn view_changes_use_one_complete_pair_and_distinct_traces() {
    reject(
        "axis g both xscale=log yscale=linear xlimits=0..1 ylimits=0..2",
        "E4006",
        "axis",
    );
    for (limits, marker) in [
        ("xlimits=auto ylimits=0..1", "0..1"),
        ("xlimits=2..2 ylimits=0..1", "2..2"),
        ("xlimits=0..1 ylimits=2..1", "2..1"),
        ("xlimits=-inf..2 ylimits=0..1", "-inf"),
        ("xlimits=1.. ylimits=0..1", "1.."),
    ] {
        reject(
            &format!("axis g both xscale=linear yscale=linear\n    {limits} hidden=[]"),
            "E4005",
            marker,
        );
    }
    reject(
        r#"axis g both xscale=linear yscale=log xlimits=auto ylimits=auto hidden=["a", "a"]"#,
        "E4005",
        "\"a\"",
    );
    reject("axis g bottom xlimits=0..1", "E4005", "xlimits");
    for (limits, marker) in [("(1)", "(1)"), (r#""low"..1"#, r#""low""#)] {
        reject(
            &format!(
                "axis g both xscale=linear yscale=linear xlimits={limits} ylimits=0..2 hidden=[]"
            ),
            "E4004",
            marker,
        );
    }
    reject("axis g left time=elapsed", "E4005", "elapsed");
    reject("axis g bottom time=calendar scale=log", "E4005", "calendar");
}

#[test]
fn complete_view_rejects_computed_option_forms_once() {
    let view = "axis g both xscale=log yscale=linear xlimits=0..1 ylimits=1..2 hidden=[]";
    for (old, replacement) in [
        ("0..1", "-x"),
        ("0..1", "not true"),
        ("[]", "(5)"),
        ("[]", "x"),
        ("log", "(5)"),
    ] {
        reject(&view.replace(old, replacement), "E4004", replacement);
    }
    reject(&format!("{view} extra=1"), "E4001", "extra");
    reject("plot g a style=bars barmode=(1)", "E4004", "(1)");
    let valid = view.replace("[]", r#"["fit"]"#);
    assert_eq!(
        check_commands(&parse(FileKind::Command, valid.as_bytes())),
        []
    );
    reject(&view.replace("[]", r#"["1 bad"]"#), "E4005", r#""1 bad""#);
    reject(r#"style g a overlay="root.fit""#, "E4005", r#""root.fit""#);
}

#[test]
fn summaries_link_to_one_input_and_overlays_to_a_whole_trace() {
    for (source, marker) in [
        ("plot g a vs b style=bars barmode=count", "count"),
        ("plot g a style=line barmode=count", "count"),
        ("plot g a style=bars barmode=stack", "stack"),
        ("plot g a style=bars barmode=count bins=1", "1"),
        (
            "plot g a style=bars barmode=histogram bins=100001",
            "100001",
        ),
        ("plot g a style=bars barmode=histogram bins=0", "0"),
        (r#"style g series overlay="fit1""#, "\"fit1\""),
        (r#"style g series overlay="root..fit1""#, "\"root..fit1\""),
        (r#"style g series[1] overlay="root.fit1""#, "\"root.fit1\""),
    ] {
        reject(source, "E4005", marker);
    }
    reject("plot g a style=bars barmode=histogram", "E4006", "plot");
}
