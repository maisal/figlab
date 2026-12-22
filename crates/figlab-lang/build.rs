//! Generate command names and option order without a JSON reader in wasm.

use std::{env, fs, path::PathBuf};

fn main() {
    let source = "../../spec/commands.json";
    println!("cargo::rerun-if-changed={source}");
    let table: serde_json::Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
    let mut commands = Vec::new();
    let mut options = String::from("&[");
    for entry in table["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "command")
    {
        let name = entry["name"].as_str().unwrap();
        commands.push(name);
        let keys: Vec<_> = entry["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|option| option["name"].as_str().unwrap())
            .collect();
        options.push_str(&format!("({name:?}, &{keys:?}),"));
    }
    options.push(']');
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(output.join("commands.rs"), format!("&{commands:?}")).unwrap();
    fs::write(output.join("options.rs"), options).unwrap();
}
