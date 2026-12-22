//! Byte-exact syntax fixtures and lexer boundaries.

use figlab_lang::lexer::{Position, TokenKind, lex};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn pos(line: usize, column: usize) -> Position {
    Position { line, column }
}

fn errors(bytes: &[u8]) -> Vec<(&'static str, Position)> {
    lex(bytes).errors().iter().map(|e| (e.code, e.at)).collect()
}

#[test]
fn syntax_fixtures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lang/syntax");
    for dir in ["accept", "reject"] {
        for entry in fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("figc" | "figf")
            ) {
                continue;
            }
            let raw = fs::read(&path).unwrap();
            let expected: Value =
                serde_json::from_slice(&fs::read(path.with_extension("expected.json")).unwrap())
                    .unwrap();
            let lexical: Vec<_> = expected["errors"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["code"].as_str().unwrap().starts_with("E1"))
                .cloned()
                .collect();
            let actual: Vec<_> = lex(&raw)
                .errors()
                .into_iter()
                .map(|e| json!({"code":e.code,"line":e.at.line,"column":e.at.column}))
                .collect();
            assert_eq!(actual, lexical, "{}", path.display());
        }
    }
}

#[test]
fn continuations_keep_physical_positions() {
    let file = lex(
        "\u{feff}let s = \"Å\t\"\"//\" +\r\n// comment\r\n  \"µ😀\"\r\n      + 1   // end"
            .as_bytes(),
    );
    assert_eq!(file.errors(), []);
    assert_eq!(file.lines.len(), 1);
    let tokens = &file.lines[0].tokens;
    assert_eq!(tokens[0].start, pos(1, 1));
    assert_eq!(tokens[3].kind, TokenKind::String);
    assert_eq!(tokens[3].text, "\"Å\t\"\"//\"");
    assert_eq!(tokens[4].start, pos(1, 18));
    assert_eq!(tokens[5].start, pos(3, 3));
    assert_eq!(tokens[5].end(), pos(3, 7));
    assert_eq!(tokens.last().unwrap().end(), pos(4, 10));
}

#[test]
fn only_adjacent_documentation_belongs_to_a_function() {
    let file = lex(b"/// old\n\n/// old\n// break\n/// help\n  /// x: sample\nfn a(x) =\n    x\n/// ordinary\nhelp\nfn b(x) = x");
    assert_eq!(file.errors(), []);
    assert_eq!(file.lines.len(), 3);
    assert_eq!(
        file.lines[0].documentation,
        [(pos(5, 1), "/// help"), (pos(6, 3), "/// x: sample")]
    );
    assert_eq!(file.lines[0].tokens.last().unwrap().start, pos(8, 5));
    assert!(file.lines[1].documentation.is_empty());
    assert!(file.lines[2].documentation.is_empty());
}

#[test]
fn comments_do_not_end_statements_but_blanks_do() {
    let file = lex(b"x = 1\n // note\n  + 2\n \n  + 3");
    assert_eq!(file.lines.len(), 2);
    assert_eq!(file.lines[0].tokens.len(), 5);
    assert_eq!(file.lines[1].error.unwrap().code, "E1001");
}

#[test]
fn ranges_lengths_colors_and_signs_are_separate_tokens() {
    use TokenKind::*;
    let file = lex(b"1..9 -2.3E-2mm 5cm +8in 9pt #012AbC #0123abCD name_2");
    assert_eq!(file.errors(), []);
    let tokens: Vec<_> = file.lines[0]
        .tokens
        .iter()
        .map(|t| (t.kind, t.text))
        .collect();
    assert_eq!(
        tokens,
        [
            (Number, "1"),
            (Symbol, ".."),
            (Number, "9"),
            (Symbol, "-"),
            (Length, "2.3E-2mm"),
            (Length, "5cm"),
            (Symbol, "+"),
            (Length, "8in"),
            (Length, "9pt"),
            (Color, "#012AbC"),
            (Color, "#0123abCD"),
            (Word, "name_2"),
        ]
    );
}

#[test]
fn operators_take_the_longest_match() {
    let all = "+ - * / ^ = += -= *= /= . .. == != < <= > >= ( ) [ ] , |";
    let file = lex(all.as_bytes());
    assert_eq!(file.errors(), []);
    let tokens = &file.lines[0].tokens;
    assert!(
        tokens
            .iter()
            .map(|t| t.text)
            .eq(all.split_ascii_whitespace())
    );
    assert!(tokens.iter().all(|t| t.kind == TokenKind::Symbol));
}

#[test]
fn malformed_literals_and_long_names() {
    for value in [
        "5px", "1mmx", "7e", "3E+", "5.6e-", "1e2.", "1e2e3", "1e999in", "0.1.",
    ] {
        assert_eq!(errors(value.as_bytes()), [("E1005", pos(1, 1))], "{value}");
    }
    for value in ["#", "#gg1111", "#1234567", "#123456789"] {
        assert_eq!(errors(value.as_bytes()), [("E1006", pos(1, 1))], "{value}");
    }
    assert!(errors(&[b'x'; 255]).is_empty());
    assert_eq!(errors(&[b'x'; 256]), [("E1008", pos(1, 1))]);
}

#[test]
fn bad_bytes_even_in_strings_and_comments() {
    let source = b"\xef\xbb\xbf\"\xc3\x85\xff\"\r\n// \t\xff\n\"a\rb\"\n// x\r";
    assert_eq!(
        errors(source),
        [
            ("E1004", pos(1, 3)),
            ("E1004", pos(2, 5)),
            ("E1003", pos(3, 3)),
            ("E1003", pos(4, 5)),
        ]
    );
    assert_eq!(errors(b"  \tlet bad = .2"), [("E1002", pos(1, 3))]);
}

#[test]
fn malformed_header_and_body_preserve_nested_blocks() {
    let file = lex(b"for i in\n  0..2 do // outer\n    for j in .5 do\n        a = @\n            + $\n        x = 1\n    end\n    b = 5px\nend\nhelp");
    assert_eq!(file.lines.len(), 8);
    assert_eq!(file.lines[3].tokens[0].start, pos(6, 9));
    assert_eq!(file.lines[7].tokens[0].text, "help");
    assert_eq!(
        file.errors()
            .iter()
            .map(|e| (e.code, e.at))
            .collect::<Vec<_>>(),
        [
            ("E1005", pos(3, 14)),
            ("E1003", pos(4, 13)),
            ("E1005", pos(8, 9)),
        ]
    );
}

#[test]
fn block_errors_are_independent_of_statement_errors() {
    let source = b"for i in 0..2 do\n    for j in 1..2 do\n        @\nend\nend";
    assert_eq!(
        errors(source),
        [
            ("E1010", pos(2, 5)),
            ("E1003", pos(3, 9)),
            ("E1009", pos(5, 1))
        ]
    );
}

#[test]
fn tabs_in_indentation_do_not_cause_block_errors() {
    let source = b"for i in 1..2 do\n\tfor j in 1..2 do\n        x = j\n    end\n \tend";
    assert_eq!(errors(source), [("E1002", pos(2, 1)), ("E1002", pos(5, 2))]);
    assert_eq!(errors(b"    // \xff"), [("E1004", pos(1, 8))]);
}

#[test]
fn a_cut_header_does_not_swallow_the_body() {
    for (header, code, at) in [
        (&b"for i in \xff do"[..], "E1004", pos(1, 10)),
        (b"for i in x\r do", "E1003", pos(1, 11)),
        (b"for i in \"x do", "E1007", pos(1, 10)),
        (b"for i in\n   \xff do", "E1004", pos(2, 4)),
    ] {
        let mut source = header.to_vec();
        source.extend_from_slice(b"\n    x = @\n    for j in 1..2 do\n        y = 2\n    end\nend");
        let file = lex(&source);
        assert_eq!(file.lines.len(), 6);
        assert_eq!(file.lines[1].tokens[0].text, "x");
        assert_eq!(file.lines[2].tokens[0].text, "for");
        assert_eq!(
            errors(&source),
            [(code, at), ("E1003", pos(at.line + 1, 9))]
        );
    }
}

#[test]
fn bad_comments_do_not_change_continuations_or_body_depth() {
    let source = b"x = 1 +\n// \xff\n    2\nfor i in 1..2 do\n// \xff\n    x = @\n    y = .5\nend";
    let file = lex(source);
    assert_eq!(file.lines.len(), 5);
    assert_eq!(file.lines[0].tokens[4].start, pos(3, 5));
    assert_eq!(file.lines[2].tokens[0].text, "x");
    assert_eq!(file.lines[3].tokens[0].text, "y");
    assert_eq!(
        errors(source),
        [
            ("E1004", pos(2, 4)),
            ("E1004", pos(5, 4)),
            ("E1003", pos(6, 9)),
            ("E1005", pos(7, 9)),
        ]
    );
}

#[test]
fn only_a_matching_end_closes_the_block() {
    assert_eq!(
        errors(b"for i in 1..2 do\n  end"),
        [
            ("E1010", pos(1, 1)),
            ("E1009", pos(2, 3)),
            ("E1001", pos(2, 3))
        ]
    );
    assert_eq!(
        errors(b"for i in 1..2 do\n    end\nend"),
        [("E1009", pos(2, 5))]
    );
}

#[test]
fn bad_byte_at_the_first_non_space_character_is_reported() {
    assert_eq!(errors(b"  \xff"), [("E1004", pos(1, 3))]);
    assert_eq!(errors(b"  x = \xff"), [("E1001", pos(1, 3))]);
}

#[test]
fn a_tab_can_start_a_continuation_during_recovery() {
    let file = lex(b"x = 1 +\n\t2\nhelp");
    assert_eq!(file.lines.len(), 2);
    assert_eq!(file.lines[0].tokens.last().unwrap().start, pos(2, 2));
    assert_eq!(file.lines[0].error.unwrap().code, "E1002");

    let file = lex(b"let a = 1\n\tlet b = 2");
    assert_eq!(file.lines.len(), 2);
    assert!(file.lines[0].error.is_none());
    assert_eq!(file.lines[1].error.unwrap().code, "E1002");
}

#[test]
fn a_comment_can_have_both_a_tab_and_an_invalid_byte() {
    assert_eq!(
        errors(b"\t// \xff"),
        [("E1002", pos(1, 1)), ("E1004", pos(1, 5))]
    );
}
