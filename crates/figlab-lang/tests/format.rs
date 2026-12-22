//! Canonical formatting and preservation of the parser's input.

use figlab_lang::{
    format,
    lexer::{Position, TokenKind, lex},
    parser::{FileKind, Statement, StatementKind, parse},
};
use std::{collections::BTreeSet, fs, path::Path};

fn find_options(statements: &[Statement<'_>], starts: &mut BTreeSet<Position>) {
    for statement in statements {
        match &statement.kind {
            StatementKind::For { body, .. } => find_options(body, starts),
            StatementKind::Command { options, .. } => {
                starts.extend(options.iter().map(|o| o.name.start));
            }
            _ => {}
        }
    }
}

#[derive(Debug, PartialEq)]
struct Line<'a> {
    indent: usize,
    documentation: Vec<&'a str>,
    parts: Vec<Vec<String>>,
}

// Compare the full input to the parser, down to parentheses and delimiters.
// Only source positions, number spelling and command option order may vary.
fn structure(kind: FileKind, source: &[u8]) -> Vec<Line<'_>> {
    let tree = parse(kind, source);
    assert_eq!(tree.errors, [], "{}", String::from_utf8_lossy(source));
    let mut options = BTreeSet::new();
    find_options(&tree.statements, &mut options);
    let mut lines = Vec::new();
    for line in lex(source).lines {
        let mut parts = vec![Vec::new()];
        for token in line.tokens {
            if options.contains(&token.start) {
                parts.push(Vec::new());
            }
            let text = match token.kind {
                TokenKind::Number | TokenKind::Length => {
                    let len = token.text.len()
                        - if token.kind == TokenKind::Length {
                            2
                        } else {
                            0
                        };
                    let (number, unit) = token.text.split_at(len);
                    format!("{}{}", number.parse::<f64>().unwrap().to_bits(), unit)
                }
                _ => token.text.to_string(),
            };
            parts.last_mut().unwrap().push(text);
        }
        parts[1..].sort_by(|a, b| a[0].cmp(&b[0]));
        lines.push(Line {
            indent: line.indent,
            documentation: line.documentation.into_iter().map(|(_, s)| s).collect(),
            parts,
        });
    }
    lines
}

fn canonical(kind: FileKind, input: &[u8]) -> String {
    let text = format(kind, input).unwrap();
    assert_eq!(
        structure(kind, input),
        structure(kind, text.as_bytes()),
        "{text}"
    );
    assert_eq!(format(kind, text.as_bytes()).unwrap(), text);
    text
}

fn script(input: &str) -> String {
    canonical(FileKind::Command, input.as_bytes())
}

#[test]
fn fixture_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lang");
    for folder in ["syntax/accept", "syntax/reject", "m2"] {
        for file in fs::read_dir(root.join(folder)).unwrap() {
            let path = file.unwrap().path();
            let kind = match path.extension().and_then(|ext| ext.to_str()) {
                Some("figc") => FileKind::Command,
                Some("figf") => FileKind::Function,
                _ => continue,
            };
            let input = fs::read(&path).unwrap();
            if folder == "syntax/reject" {
                let errors = parse(kind, &input).errors;
                assert_eq!(
                    format(kind, &input).unwrap_err(),
                    errors,
                    "{}",
                    path.display()
                );
            } else {
                canonical(kind, &input);
            }
        }
    }
}

#[test]
fn examples_and_model_formulas() {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../spec/commands.json")).unwrap();
    for entry in table["entries"].as_array().unwrap() {
        for item in entry["examples"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(entry.get("body"))
        {
            script(item.as_str().unwrap());
        }
    }
}

#[test]
fn operators_calls_selectors_and_loops() {
    assert_eq!(
        script(
            "for i in 0 .. 2 do\n    for d in [ 1,2 ] do\n        a . b [ x = - 1 .. i , .. ]+=f (1, s =-2) ^ - 2 * (d+1)\n    end\nend\ncd .."
        ),
        "for i in 0..2 do\n    for d in [1, 2] do\n        a.b[x=-1..i, ..] += f(1, s=-2)^-2 * (d + 1)\n    end\nend\ncd ..\n"
    );
    assert_eq!(
        script("fit y vs x into=out init=(z=1,a=2) model=line fix=[z,a]"),
        "fit y vs x model=line init=(z=1, a=2) fix=[z, a] into=out\n"
    );
    assert_eq!(
        script("let ok=not x==2 and y>0"),
        "let ok = not x == 2 and y > 0\n"
    );
}

#[test]
fn unresolved_options_keep_their_meaning_until_command_checking() {
    assert_eq!(
        script("graph g height=45mm width=60mm width=50mm"),
        "graph g width=60mm width=50mm height=45mm\n"
    );
    assert_eq!(
        script("graph g height=45mm other=1 width=60mm"),
        "graph g height=45mm other=1 width=60mm\n"
    );
    // Moving this unknown option to the start of a line would close the block.
    let value = "x".repeat(105);
    script(&format!(
        "for i in 1..2 do\n    graph g end=\"{value}\" width=60mm\nend"
    ));
}

#[test]
fn literals_and_comments() {
    assert_eq!(
        script("\u{feff}// Å\r\nlet t=\"Å // \"\"x\"\"\"// note\r\n   \r\n// done"),
        "// Å\nlet t = \"Å // \"\"x\"\"\" // note\n\n// done\n"
    );
    assert_eq!(
        script("graph g height=45.00mm // h\n  // next\n  width=60.00mm // w"),
        "graph g\n    // next\n    width=60mm // w\n    height=45mm // h\n"
    );
    assert_eq!(script("let x=1+// sum\n  2"), "let x = 1 + // sum\n    2\n");
    assert_eq!(script(""), "");
    assert_eq!(script("// empty"), "// empty\n");
    assert_eq!(
        canonical(
            FileKind::Function,
            b"/// separate\n\n/// Line\n/// a is the slope\nfn line (x|a,b)=a*x+b"
        ),
        "/// separate\n\n/// Line\n/// a is the slope\nfn line(x | a, b) = a * x + b\n"
    );
}

#[test]
fn shortest_round_trip_including_units() {
    assert_eq!(
        script("array w=[0.00,-0.0,0.001,1.0E+03,2.5E+10,001.20,1e-999]"),
        "array w = [0, -0, 1e-3, 1e3, 25e9, 1.2, 0]\n"
    );
    assert_eq!(
        script("graph g height=1000pt width=0.010mm"),
        "graph g width=0.01mm height=1e3pt\n"
    );
    script(
        "array w=[4.9406564584124654e-324,1.7976931348623157e308,9007199254740993,0.12345678901234568]",
    );
}

#[test]
fn wrap_all_options_only_above_one_hundred_characters() {
    let n = 100 - "    load \"\" from=raw header=1".len();
    let first = "Å".repeat(n);
    assert_eq!(
        script(&format!(
            "for i in 1..2 do\n    load \"{first}\" header=1 from=raw\nend"
        )),
        format!("for i in 1..2 do\n    load \"{first}\" from=raw header=1\nend\n")
    );
    assert_eq!(
        script(&format!(
            "for i in 1..2 do\n    load \"{first}x\" header=1 from=raw\nend"
        )),
        format!(
            "for i in 1..2 do\n    load \"{first}x\"\n        from=raw\n        header=1\nend\n"
        )
    );
}

#[test]
fn long_expressions_do_not_recurse() {
    script(&format!("let x=0{}", "+1".repeat(10_000)));
}
