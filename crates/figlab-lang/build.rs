//! Generate command names, rules and help at build time to avoid a JSON reader in wasm.

#[path = "build/help.rs"]
mod help;

use serde_json::Value;
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let source = "../../spec/commands.json";
    println!("cargo::rerun-if-changed={source}");
    let table: serde_json::Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
    let commands: Vec<_> = table["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "command")
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(output.join("help.rs"), help::generate(&table)).unwrap();
    fs::write(output.join("commands.rs"), format!("&{commands:?}")).unwrap();
    fs::write(output.join("rules.rs"), rules_table(&table)).unwrap();
    fs::write(output.join("functions.rs"), signatures(&table)).unwrap();
    messages(&output);
}

fn signatures(table: &Value) -> String {
    let mut code = String::from("match name {\n");
    for entry in table["entries"].as_array().unwrap() {
        if entry["kind"] != "function" {
            continue;
        }
        writeln!(code, "{:?} => Some(&[", entry["name"].as_str().unwrap()).unwrap();
        for arg in entry["args"].as_array().unwrap() {
            let name = arg["name"].as_str().unwrap();
            let kind = arg["type"].as_str().unwrap();
            let named = arg["named"] == true;
            let optional = arg["optional"] == true;
            let default = arg["default"].as_f64();
            let dims = arg.get("dims").map_or("[]".into(), Value::to_string);
            writeln!(
                code,
                "Parameter {{ name: {name:?}, kind: {kind:?}, named: {named}, optional: {optional}, default: {default:?}, dims: &{dims} }},"
            ).unwrap();
        }
        code.push_str("]),\n");
    }
    code.push_str("_ => None,\n}");
    code
}

fn rules(entry: &Value, field: &str) -> String {
    let mut result = String::from("&[");
    for item in entry[field].as_array().into_iter().flatten() {
        let name = item["name"].as_str().unwrap();
        let required = match field {
            "args" => item["optional"] != true,
            _ => item["required"] == true,
        };
        let types = match &item["type"] {
            Value::Array(types) => types.iter().map(|v| v.as_str().unwrap()).collect(),
            value => vec![value.as_str().unwrap()],
        };
        let values: Vec<_> = item["values"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| v.as_str().unwrap())
            .collect();
        let default = item.get("default").map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
        let vs = item["prefix"] == "vs";
        let parent = item["parent"] == true;
        let index = item["index"] == true;
        let dims = item.get("dims").map_or("[]".into(), Value::to_string);
        let min = item["min"].as_f64();
        let max = item["max"].as_f64();
        let of = item["of"].as_str().as_slice().to_vec();
        writeln!(
            result,
            "Rule {{ name: {name:?}, dims: &{dims}, required: {required}, vs: {vs}, parent: {parent}, index: {index},
            types: &{types:?}, values: &{values:?}, default: {default:?},
            min: {min:?}, max: {max:?}, of: &{of:?} }},"
        )
        .unwrap();
    }
    result.push(']');
    result
}

fn rules_table(table: &Value) -> String {
    let palette = table["colors"].as_object().unwrap();
    let colors: Vec<_> = palette.keys().collect();
    let rgb: Vec<_> = palette.values().map(|v| v.as_str().unwrap()).collect();
    let mut code = format!(
        "const COLORS: &[&str] = &{colors:?};\nconst RGB: &[&str] = &{rgb:?};\nconst COMMANDS: &[Command] = &[\n"
    );
    for entry in table["entries"].as_array().unwrap() {
        if entry["kind"] == "command" {
            writeln!(
                code,
                "Command {{ name: {:?}, args: {}, options: {} }},",
                entry["name"].as_str().unwrap(),
                rules(entry, "args"),
                rules(entry, "options")
            )
            .unwrap();
        }
    }
    code.push_str("];\n");
    code.push_str("const MODELS: &[(&str, &[&str], &[&str])] = &[\n");
    for model in table["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "model")
    {
        let names = |field: &str| {
            model[field]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| v["name"].as_str().unwrap())
                .collect::<Vec<_>>()
        };
        writeln!(
            code,
            "({:?}, &{:?}, &{:?}),",
            model["name"].as_str().unwrap(),
            names("params"),
            names("derived")
        )
        .unwrap();
    }
    code.push_str("];\n");
    code
}

fn messages(out: &std::path::Path) {
    let source = "../../spec/errors.json";
    println!("cargo::rerun-if-changed={source}");
    let errors: serde_json::Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
    let mut code = String::from("const MESSAGES: &[(&str, &str)] = &[\n");
    for error in errors["errors"].as_array().unwrap() {
        let id = error["code"].as_str().unwrap();
        let summary = error["name"].as_str().unwrap().replace('_', " ");
        writeln!(code, "({id:?}, {summary:?}),").unwrap();
    }
    code.push_str("];\n");
    fs::write(out.join("messages.rs"), code).unwrap();
}
