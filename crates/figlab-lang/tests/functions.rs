//! Purity, cross-file calls and diagnostics from function files.

use figlab_lang::{
    checker::CommandError,
    functions::check_functions,
    help::Page,
    parser::{FileKind, Parsed, parse},
    service::analyze,
};
use std::fmt::Write;

fn file(source: &str) -> Parsed<'_> {
    parse(FileKind::Function, source.as_bytes())
}

fn positions(errors: &[CommandError]) -> Vec<(&'static str, usize, usize)> {
    errors
        .iter()
        .map(|e| (e.code, e.at.line, e.at.column))
        .collect()
}

#[test]
fn forward_calls_share_arguments_and_docs_across_files() {
    let caller = file("fn twice(x) = scale(x, 2) + offset(x)\nfn offset(x) = scale(x, 1)");
    let library = file(
        "/// Rescale each sample\n/// factor: multiplier\nfn scale(sum | factor) = sum(sum)*factor",
    );
    for files in [
        [caller, library],
        [
            file("fn scale(sum | factor) = sum(sum)*factor"),
            file("fn twice(x) = scale(x, 2)"),
        ],
    ] {
        let catalog = check_functions(&files).unwrap();
        let Page::User(scale) = catalog.lookup("scale").unwrap() else {
            panic!()
        };
        assert_eq!(scale.inputs[0].name, "sum");
        assert_eq!(scale.parameters[0].name, "factor");
        if catalog.lookup("offset").is_some() {
            assert_eq!(scale.doc, "Rescale each sample");
            assert_eq!(scale.parameters[0].doc.as_deref(), Some("multiplier"));
        }
    }
}

#[test]
fn no_replacement_catalog_when_a_file_fails() {
    let first = file("fn valid(x) = x");
    let failed = file(
        "fn valid(y) = y\nfn gauss(x) = x\nfn sum(x) = x\nfn plot(x) = x\nfn bad(x | x) = x\n/// other: misplaced\nfn next(x) = x\n/// x: first\n/// x: second\nfn dup(x) = x",
    );
    let errors = check_functions(&[first, failed]).unwrap_err();
    assert!(errors[0].is_empty());
    assert_eq!(
        positions(&errors[1]),
        [
            ("E3014", 1, 4),
            ("E3013", 2, 4),
            ("E3013", 3, 4),
            ("E3004", 4, 4),
            ("E3014", 5, 12),
            ("E3009", 6, 5),
            ("E3010", 9, 5)
        ]
    );
}

#[test]
fn recovery_checks_only_retained_bodies_and_counts_code_points() {
    let source = "\u{feff}fn bad(x) = unknown +\r\nfn next(x) = \"🚀\" + root.x\r\n    + x.a + miss\r\nfn last(x) = next(x, 1)";
    let errors = check_functions(&[file(source)]).unwrap_err();
    assert_eq!(
        positions(&errors[0]),
        [
            ("E2001", 1, 22),
            ("E3012", 2, 20),
            ("E3012", 3, 7),
            ("E3012", 3, 13),
            ("E4010", 4, 14)
        ]
    );
    assert_eq!(analyze(FileKind::Function, source).1, errors[0]);
}

#[test]
fn check_every_operand_including_coordinate_bounds_and_named_values() {
    let source =
        "fn test(x | n) = if not (x < lo) then [-a, x[x=start..stop]] else ramp(n, step=b)";
    let errors = check_functions(&[file(source)]).unwrap_err();
    // The range x[...] is an array inside a list of scalars. Report that
    // mismatch as well as both out-of-scope endpoints.
    let expected: Vec<_> = ["lo)", "a,", "x[", "start", "stop", "b)"]
        .iter()
        .map(|s| {
            (
                if *s == "x[" { "E4004" } else { "E3012" },
                1,
                source.find(s).unwrap() + 1,
            )
        })
        .collect();
    assert_eq!(positions(&errors[0]), expected);
}

#[test]
fn user_calls_take_only_positional_inputs_then_parameters() {
    let caller = "fn g(x) = f(x) + f(x, a=1) + f(x, 1, 2) + f(x, 1) + f()";
    let errors = check_functions(&[file(caller), file("fn f(x|a) = a*x")]).unwrap_err();
    assert_eq!(
        positions(&errors[0]),
        [
            ("E4010", 1, 11),
            ("E4010", 1, 18),
            ("E4010", 1, 30),
            ("E4010", 1, 53)
        ]
    );
    assert!(errors[1].is_empty());
}

#[test]
fn document_defers_only_calls_that_may_be_in_another_file() {
    let source = "fn g(x) = other(x) + f(x, x) + unknown\nfn f(x) = x\nfn self(x) = self(x)";
    let errors = check_functions(&[file(source)]).unwrap_err();
    assert_eq!(
        positions(&errors[0]),
        [
            ("E3001", 1, 11),
            ("E4010", 1, 22),
            ("E3012", 1, 32),
            ("E3011", 3, 14)
        ]
    );
    assert_eq!(analyze(FileKind::Function, source).1, errors[0][1..]);
}

#[test]
fn cycles_point_at_the_call_closing_each_path() {
    let front = file("fn first(x) = last(x)\nfn separate(x) = separate(x)");
    let back = file("fn last(x) = if x then first(x) else 0");
    let errors = check_functions(&[front, back]).unwrap_err();
    assert_eq!(positions(&errors[0]), [("E3011", 2, 18)]);
    assert_eq!(positions(&errors[1]), [("E3011", 1, 24)]);
}

#[test]
fn deep_calls_and_flat_expressions_do_not_recurse() {
    let mut source = String::new();
    for i in 0..10000 {
        writeln!(&mut source, "fn f{i}(x) = f{}(x)", i + 1).unwrap();
    }
    source.push_str("fn f10000(x) = ");
    source.push_str(&"x + ".repeat(20000));
    source.push_str("f0(x)");
    let errors = check_functions(&[file(&source)]).unwrap_err();
    assert_eq!(positions(&errors[0]), [("E3011", 10001, 80016)]);
}

#[test]
fn bad_headers_keep_valid_names_for_later_checks() {
    let source = "/// typo: bad\nfn f(x)=x\nfn f(y)=y\nfn g(x,x|x)=x\nfn h(x)=g(x)";
    let errors = check_functions(&[file(source)]).unwrap_err();
    assert_eq!(
        positions(&errors[0]),
        [
            ("E3009", 1, 5),
            ("E3014", 3, 4),
            ("E3014", 4, 8),
            ("E3014", 4, 10),
            ("E4010", 5, 9)
        ]
    );
    assert_eq!(analyze(FileKind::Function, source).1, errors[0]);

    let files = [
        file("/// x: one\n/// x: two\n/// bad: other\nfn f(x)=x"),
        file("fn f(x)=x"),
    ];
    let errors = check_functions(&files).unwrap_err();
    assert_eq!(positions(&errors[0]), [("E3010", 2, 5), ("E3009", 3, 5)]);
    assert_eq!(positions(&errors[1]), [("E3014", 1, 4)]);
}

#[test]
fn model_and_command_names_cannot_be_calls_even_during_recovery() {
    let source = "fn gauss(x)=x\nfn f(x)=gauss(x,x) + plot(x)";
    let errors = check_functions(&[file(source)]).unwrap_err();
    assert_eq!(
        positions(&errors[0]),
        [("E3013", 1, 4), ("E3001", 2, 9), ("E3001", 2, 22)]
    );
    assert_eq!(analyze(FileKind::Function, source).1, errors[0]);
}

#[test]
fn outside_reference_names_the_whole_path() {
    let errors = check_functions(&[file("fn f(x)=x.a")]).unwrap_err();
    assert_eq!(positions(&errors[0]), [("E3012", 1, 9)]);
    assert!(errors[0][0].message.contains("'x.a'"));
}
