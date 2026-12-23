//! Check the v0.2 function names and the expressions used by built-in models.

use figlab_core::{
    fit::{Options, models::Builtin},
    names::validate_name,
};
use figlab_lang::{
    lexer::TokenKind,
    parser::{ExprId, ExprKind, FileKind, Parsed, StatementKind, parse},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn catalog() -> Value {
    serde_json::from_str(include_str!("../../../spec/commands.json")).unwrap()
}

#[test]
fn function_signatures_and_names_available_to_arrays() {
    let catalog = catalog();
    let mut functions = BTreeMap::new();
    for entry in catalog["entries"].as_array().unwrap() {
        let name = entry["name"].as_str().unwrap();
        if entry["kind"] == "function" {
            functions.insert(name, entry);
        }
        if entry["kind"] != "command" {
            // E3013 applies to user functions. Arrays can still use these names.
            validate_name(name).unwrap();
        }
    }

    // Review additions as well as removals. Adding a function can break a .figf file.
    let arg = |name: &str, ty: &str| json!({"name": name, "type": ty});
    let m = json!({"name":"m", "type":"integer", "optional":true});
    let n = arg("n", "integer");
    let w = arg("w", "array");
    let ramp = json!([
        n,
        {"name":"start", "type":"number", "named":true, "optional":true, "default":0},
        {"name":"step", "type":"number", "named":true, "optional":true, "default":1},
        {"name":"unit", "type":"string", "named":true, "optional":true}
    ]);
    let bins = json!({"name":"bins", "type":"integer", "named":true});
    let vector = json!({"name":"w", "type":"array", "dims":[1]});
    let with_y = json!({"name":"w", "type":"array", "dims":[2, 3, 4]});
    for (names, args, result) in [
        (
            "exp ln sqrt sin round trunc",
            json!([arg("x", "value")]),
            "value",
        ),
        ("max sum", json!([w]), "number"),
        ("ramp", ramp, "array"),
        ("zeros", json!([n, m]), "array"),
        ("fill", json!([arg("value", "number"), n, m]), "array"),
        ("repeat", json!([vector, arg("m", "integer")]), "array"),
        ("values xvalues index", json!([w]), "array"),
        ("yvalues", json!([with_y]), "array"),
        ("histogram", json!([w, bins]), "array"),
        ("count", json!([arg("s", "array")]), "array"),
        (
            "textcells",
            json!([{"name":"s", "type":"array", "dims":[1]}]),
            "array",
        ),
        ("str", json!([arg("x", "number")]), "string"),
        ("num", json!([arg("s", "string")]), "number"),
        ("nameof", json!([arg("o", "object")]), "string"),
        ("folders arrays", json!([arg("f", "folder")]), "collection"),
        (
            "voigtpeak",
            json!([arg("x", "value"), arg("wg", "number"), arg("wl", "number")]),
            "value",
        ),
    ] {
        for name in names.split_whitespace() {
            let function = functions
                .remove(name)
                .unwrap_or_else(|| panic!("missing {name}"));
            let mut actual = function["args"].clone();
            for item in actual.as_array_mut().unwrap() {
                item.as_object_mut().unwrap().remove("doc");
            }
            assert_eq!(actual, args, "{name}");
            assert_eq!(function["returns"]["type"], result, "{name}");
        }
    }
    assert!(functions.is_empty(), "new names: {:?}", functions.keys());
}

#[test]
fn every_builtin_model_explains_its_initial_estimates() {
    let catalog = catalog();
    let entries = catalog["entries"].as_array().unwrap();
    for model in Builtin::ALL {
        let name = model.name();
        let guess = entries
            .iter()
            .find(|e| e["kind"] == "model" && e["name"] == name)
            .and_then(|e| e["guess"].as_str());
        assert!(
            guess.is_some_and(|text| !text.trim().is_empty()),
            "missing initial estimates for {name}"
        );
    }
}

#[test]
fn fit_uses_the_solver_iteration_limit() {
    let catalog = catalog();
    let fit = catalog["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "fit")
        .unwrap();
    let limit = fit["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == "maxiter")
        .unwrap();
    assert_eq!(limit["default"], Options::default().maxiter);
}

fn expression(text: &str) -> (Parsed<'_>, ExprId) {
    let tree = parse(FileKind::Command, text.as_bytes());
    assert_eq!(tree.errors, [], "{text}");
    assert_eq!(tree.statements.len(), 1, "{text}");
    let StatementKind::Evaluate(root) = tree.statements[0].kind else {
        panic!("expected a single expression in {text}");
    };
    (tree, root)
}

// The core checks the lower bound against the comparison at the end of the
// string. Check that its left operand is the parameter that owns the bound.
fn check_bound(name: &str, condition: &str) {
    let (tree, root) = expression(condition);
    let ExprKind::Binary { left, op, right } = &tree[root].kind else {
        panic!("expected a bound on {name} in {condition}");
    };
    let ExprKind::Ref(path) = &tree[*left].kind else {
        panic!("expected a parameter on the left in {condition}");
    };
    assert!(
        matches!(path.as_slice(), [p] if p.text == name),
        "expected {name} in {condition}"
    );
    assert!(matches!(op.text, ">" | ">="), "{condition}");
    assert!(
        matches!(&tree[*right].kind, ExprKind::Literal(t) if t.text == "0"),
        "{condition}"
    );
}

// The built-in formulas use scalar arithmetic and positional calls. Check each
// call against its signature, including any calls nested inside the arguments.
fn check_formula(entries: &[Value], text: &str, variables: &[&str]) {
    let (tree, root) = expression(text);
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        match &tree[id].kind {
            ExprKind::Literal(token) => assert!(
                token.kind == TokenKind::Number || token.text == "pi",
                "{text}"
            ),
            ExprKind::Ref(path) => {
                assert_eq!(path.len(), 1, "{text}");
                assert!(variables.contains(&path[0].text), "{text}");
            }
            ExprKind::Group(value) => pending.push(*value),
            ExprKind::Unary { op, value } => {
                assert_eq!(op.text, "-", "{text}");
                pending.push(*value);
            }
            ExprKind::Binary { left, op, right } => {
                assert!(matches!(op.text, "+" | "-" | "*" | "/" | "^"), "{text}");
                pending.extend([left, right]);
            }
            ExprKind::Call { name, args, named } => {
                let function = entries
                    .iter()
                    .find(|e| e["name"] == name.text && e["kind"] == "function")
                    .unwrap_or_else(|| panic!("unknown function in {text}"));
                let signature = function["args"].as_array().unwrap();
                assert!(named.is_empty(), "{text}");
                assert_eq!(args.len(), signature.len(), "{text}");
                for arg in signature {
                    assert_ne!(arg["named"], true, "{text}");
                    assert!(
                        matches!(arg["type"].as_str(), Some("value" | "number")),
                        "{text}"
                    );
                }
                assert!(
                    matches!(
                        function["returns"]["type"].as_str(),
                        Some("value" | "number")
                    ),
                    "{text}"
                );
                pending.extend(args);
            }
            expr => panic!("unexpected {expr:?} in {text}"),
        }
    }
}

#[test]
fn model_expressions_use_scalar_calls_and_local_names() {
    let catalog = catalog();
    let entries = catalog["entries"].as_array().unwrap();
    for model in entries.iter().filter(|e| e["kind"] == "model") {
        let mut variables = Vec::new();
        for param in model["params"].as_array().unwrap() {
            let name = param["name"].as_str().unwrap();
            validate_name(name).unwrap();
            variables.push(name);
            if let Some(condition) = param["constraint"].as_str() {
                check_bound(name, condition);
            }
        }
        for d in model["derived"].as_array().into_iter().flatten() {
            check_formula(entries, d["expr"].as_str().unwrap(), &variables);
        }
        let input = model["inputs"][0].as_str().unwrap();
        validate_name(input).unwrap();
        variables.push(input);
        check_formula(entries, model["body"].as_str().unwrap(), &variables);
    }
}
