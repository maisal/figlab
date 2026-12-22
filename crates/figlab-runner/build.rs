//! Generate short error summaries for the runner.

use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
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
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("messages.rs"), code).unwrap();
}
