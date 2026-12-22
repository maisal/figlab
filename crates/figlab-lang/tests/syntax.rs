//! Syntax conformance tests shared by the parser and lexer.

use figlab_lang::{
    lexer::lex,
    parser::{FileKind, parse},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn syntax_fixtures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lang/syntax");
    for dir in ["accept", "reject"] {
        for entry in fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            let file = match path.extension().and_then(|ext| ext.to_str()) {
                Some("figc") => FileKind::Command,
                Some("figf") => FileKind::Function,
                _ => continue,
            };
            let raw = fs::read(&path).unwrap();
            let expected: Value =
                serde_json::from_slice(&fs::read(path.with_extension("expected.json")).unwrap())
                    .unwrap();
            assert_eq!(expected["mode"], "parse");
            let parsed: Vec<_> = parse(file, &raw)
                .errors
                .into_iter()
                .map(|e| json!({"code":e.code,"line":e.at.line,"column":e.at.column}))
                .collect();
            assert_eq!(
                Value::Array(parsed),
                expected["errors"],
                "{}",
                path.display()
            );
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
fn command_table_examples_and_model_formulas() {
    let table: Value = serde_json::from_str(include_str!("../../../spec/commands.json")).unwrap();
    for entry in table["entries"].as_array().unwrap() {
        let examples = entry["examples"].as_array().into_iter().flatten();
        for item in examples.chain(entry.get("body")) {
            let text = item.as_str().unwrap();
            let result = parse(FileKind::Command, text.as_bytes());
            assert_eq!(result.errors, [], "{text}");
        }
    }
}
