//! Check generated pages and private function documentation against the language.

use figlab_lang::{
    help::{BUILTINS, Catalog, Page},
    parser::{FileKind, parse},
};
use serde_json::Value;

#[test]
fn all_public_entries_match_the_command_table() {
    let table: Value = serde_json::from_str(include_str!("../../../spec/commands.json")).unwrap();
    let expected = table["entries"].as_array().unwrap();
    assert_eq!(BUILTINS.len(), expected.len());
    let catalog = Catalog::default();
    let index = Page::Index(&catalog).to_string();
    for (entry, value) in BUILTINS.iter().zip(expected) {
        assert_eq!(entry.name, value["name"]);
        assert_eq!(entry.kind, value["kind"]);
        assert_eq!(&serde_json::from_str::<Value>(entry.json).unwrap(), value);
        assert!(index.split([',', ' ', '\n']).any(|word| word == entry.name));
        let page = catalog.lookup(entry.name).unwrap().to_string();
        let contains = |v: &Value| {
            if let Some(s) = v.as_str() {
                assert!(page.contains(s), "{} lacks {s}", entry.name);
            }
        };
        for key in ["name", "doc", "body", "display", "guess"] {
            contains(&value[key]);
        }
        contains(&value["returns"]["doc"]);
        for key in [
            "args", "options", "creates", "params", "derived", "examples",
        ] {
            for field in value[key].as_array().into_iter().flatten() {
                contains(field);
                for detail in ["name", "doc", "constraint", "expr"] {
                    contains(&field[detail]);
                }
                if let Some(unit) = field["unit"].as_str() {
                    assert!(page.contains(&format!("(unit {unit})")));
                }
                for choice in field["values"].as_array().into_iter().flatten() {
                    contains(choice);
                }
                for child in field["contents"].as_array().into_iter().flatten() {
                    contains(&child["name"]);
                    contains(&child["doc"]);
                }
            }
        }
    }
}

#[test]
fn only_adjacent_comments_describe_the_function_and_its_arguments() {
    let mut catalog = Catalog::default();
    let source = "/// ignored\r\n\r\n/// Peak α\r\n/// a: height\r\n/// x: position\r\n/// Width in meV\r\nfn peak(x | w, a) = 91723 + a*x/w\r\nfn ratio(a, b) = a/b";
    catalog
        .add_functions(&parse(FileKind::Function, source.as_bytes()))
        .unwrap();
    let page = catalog.lookup("peak").unwrap();
    assert!(!page.to_string().contains("91723"));
    let Page::User(function) = page else { panic!() };
    assert_eq!(function.doc, "Peak α\nWidth in meV");
    assert_eq!(function.inputs[0].doc.as_deref(), Some("position"));
    assert_eq!(function.parameters[0].name, "w");
    assert_eq!(function.parameters[0].doc, None);
    assert_eq!(function.parameters[1].doc.as_deref(), Some("height"));
    assert_eq!(
        catalog.lookup("ratio").unwrap().to_string(),
        "fn ratio(a, b)\n"
    );
    assert!(catalog.lookup("Peak").is_none());
    assert!(Catalog::default().lookup("peak").is_none());
}

#[test]
fn malformed_files_do_not_publish_partial_help_or_replace_a_builtin() {
    for (bad, code, line, column) in [
        ("  ///  a: no\nfn b(x) = x", "E3009", 2, 8),
        ("/// x: one\n/// x: two\nfn b(x) = x", "E3010", 3, 5),
        ("fn gauss(x) = x", "E3013", 2, 4),
        ("fn sum(x) = x", "E3013", 2, 4),
        ("fn fit(x) = x", "E3004", 2, 4),
        ("fn b(x | x) = x", "E3014", 2, 10),
        ("fn good(x) = x", "E3014", 2, 4),
        ("fn b(x) =", "E2001", 2, 10),
    ] {
        let mut catalog = Catalog::default();
        let src = format!("fn good(x) = x\n{bad}");
        let error = catalog
            .add_functions(&parse(FileKind::Function, src.as_bytes()))
            .unwrap_err();
        assert_eq!(
            (error.code, error.at.line, error.at.column),
            (code, line, column),
            "{bad}"
        );
        assert!(catalog.lookup("good").is_none());
        assert!(matches!(catalog.lookup("gauss"), Some(Page::Builtin(_))));
    }
}
