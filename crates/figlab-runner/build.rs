//! Compile argument and option checks into tables without a runtime JSON reader.

use serde_json::Value;
use std::{env, fmt::Write, fs, path::PathBuf};

fn read(source: &str) -> Value {
    println!("cargo::rerun-if-changed={source}");
    serde_json::from_slice(&fs::read(source).unwrap()).unwrap()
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
        let min = item["min"].as_f64();
        let max = item["max"].as_f64();
        let of = item["of"].as_str().as_slice().to_vec();
        writeln!(
            result,
            "Rule {{ name: {name:?}, required: {required}, vs: {vs}, parent: {parent},
            types: &{types:?}, values: &{values:?}, default: {default:?},
            min: {min:?}, max: {max:?}, of: &{of:?} }},"
        )
        .unwrap();
    }
    result.push(']');
    result
}

fn main() {
    let table = read("../../spec/commands.json");
    let colors: Vec<_> = table["colors"].as_object().unwrap().keys().collect();
    let mut code =
        format!("const COLORS: &[&str] = &{colors:?};\nconst COMMANDS: &[Command] = &[\n");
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
    code.push_str("];\nconst MESSAGES: &[(&str, &str)] = &[\n");
    let errors = read("../../spec/errors.json");
    for error in errors["errors"].as_array().unwrap() {
        let id = error["code"].as_str().unwrap();
        let summary = error["name"].as_str().unwrap().replace('_', " ");
        writeln!(code, "({id:?}, {summary:?}),").unwrap();
    }
    code.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("rules.rs"), code).unwrap();
}
