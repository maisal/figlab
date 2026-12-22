//! Generate the command names at build time to avoid a JSON reader in wasm.

use std::{env, fs, path::PathBuf};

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
    fs::write(output.join("commands.rs"), format!("&{commands:?}")).unwrap();
}
