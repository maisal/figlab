//! Physical positions and checker results shared by the editor and CLI.

use figlab_lang::{
    checker::check_commands,
    error_summary,
    parser::{FileKind, parse},
    service::analyze,
};

#[test]
fn spans_survive_continuation_comments_and_broken_quotes() {
    let text = "\u{feff}plot g y label=\"🚀//α\" // note\r\n    size=2pt color=#ff0000\r\n// end\nlet name = \"";
    let (spans, errors) = analyze(FileKind::Command, text);
    let positions: Vec<_> = spans
        .iter()
        .filter(|s| !matches!(s.role, "name" | "symbol"))
        .map(|s| {
            (
                s.role,
                s.text,
                s.start.line,
                s.start.column,
                s.end,
                s.statement,
            )
        })
        .collect();
    assert_eq!(
        positions,
        [
            ("command", "plot", 1, 1, 5, 1),
            ("option", "label", 1, 10, 15, 1),
            ("string", "\"🚀//α\"", 1, 16, 22, 1),
            ("comment", "// note", 1, 23, 30, 0),
            ("option", "size", 2, 5, 9, 1),
            ("length", "2pt", 2, 10, 13, 1),
            ("option", "color", 2, 14, 19, 1),
            ("color", "#ff0000", 2, 20, 27, 1),
            ("comment", "// end", 3, 1, 7, 0),
            ("keyword", "let", 4, 1, 4, 4),
            ("invalid", "\"", 4, 12, 13, 4),
        ]
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "E1007");
}

#[test]
fn diagnostics_match_the_parser_and_checker_in_source_order() {
    let source = "plot g y style=bad\nlet x =\nhelp fit\nfit y model=line init=(a=1,b=2) into=result bogus=3";
    let parsed = parse(FileKind::Command, source.as_bytes());
    let command = check_commands(&parsed);
    let (spans, errors) = analyze(FileKind::Command, source);
    assert_eq!(errors.len(), 3);
    assert_eq!(errors[0], command[0]);
    assert_eq!(errors[1].at, parsed.errors[0].at);
    assert_eq!(errors[1].code, parsed.errors[0].code);
    assert_eq!(errors[1].message, error_summary(parsed.errors[0].code));
    assert_eq!(errors[2], command[1]);
    let options: Vec<_> = spans
        .iter()
        .filter(|s| s.role == "option")
        .map(|s| s.text)
        .collect();
    assert_eq!(options, ["style", "model", "init", "into", "bogus"]);
    assert!(spans.iter().any(|s| s.text == "fit" && s.role == "name"));
}

#[test]
fn functions_use_their_own_grammar() {
    let code = "/// input\nfn sq(x) = x^2";
    let (spans, errors) = analyze(FileKind::Function, code);
    assert_eq!(spans[0].role, "comment");
    assert_eq!(spans.last().unwrap().role, "number");
    assert!(errors.is_empty());
    assert_eq!(analyze(FileKind::Command, code).1[0].code, "E2009");
}
