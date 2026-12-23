//! Language worker entry point. This module has no array store or interpreter.

use std::collections::{BTreeMap, BTreeSet};

use figlab_lang::{
    checker::semantic::{Dimensions, Element, Entry, Project, Signature},
    parser::FileKind,
    service,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

/// Identify the loaded module in the production smoke test.
#[wasm_bindgen]
pub fn package_name() -> String {
    env!("CARGO_PKG_NAME").to_owned()
}

#[derive(Serialize)]
struct Token<'a> {
    role: &'static str,
    text: &'a str,
    line: usize,
    column: usize,
    end: usize,
    statement: usize,
}

#[derive(Serialize)]
struct Diagnostic {
    code: &'static str,
    message: String,
    line: usize,
    column: usize,
}

#[derive(Serialize)]
struct Analysis<'a> {
    tokens: Vec<Token<'a>>,
    diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    registries: Option<Registries>,
}

#[derive(Serialize)]
struct Registries {
    sources: BTreeSet<String>,
    graphs: BTreeMap<String, BTreeSet<String>>,
}

// The worker owns a versioned NameIndex. Ignore display metadata such as help.
#[derive(Deserialize)]
struct Index {
    folder: String,
    entries: Vec<Item>,
    sources: Option<BTreeSet<String>>,
    graphs: Option<BTreeMap<String, BTreeSet<String>>>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Item {
    Folder {
        path: String,
    },
    Variable {
        path: String,
        r#type: String,
    },
    Array {
        path: String,
        r#type: String,
        shape: Vec<u64>,
        coordinates: Vec<bool>,
    },
    Function {
        path: String,
        inputs: Vec<String>,
        params: Vec<String>,
    },
}

fn element(kind: &str) -> Element {
    match kind {
        "text" | "string" => Element::Text,
        "complex128" => Element::Complex,
        "number" | "float32" | "float64" | "int8" | "int16" | "int32" | "int64" | "uint8"
        | "uint16" | "uint32" | "uint64" | "datetime" => Element::Number,
        _ => Element::Unknown,
    }
}

impl From<Index> for Project {
    fn from(index: Index) -> Self {
        let mut project = Self {
            current: index.folder,
            sources: index.sources,
            graphs: index.graphs,
            ..Self::default()
        };
        for item in index.entries {
            let (key, entry) = match item {
                Item::Folder { path } => (path, Entry::Folder),
                Item::Variable { path, r#type } => (path, Entry::Variable(element(&r#type))),
                Item::Array {
                    path,
                    r#type,
                    shape,
                    coordinates,
                } => (
                    path,
                    Entry::Array(element(&r#type), Dimensions::known(&shape, &coordinates)),
                ),
                Item::Function {
                    path,
                    inputs,
                    params,
                } => {
                    project.functions.insert(
                        path,
                        Signature {
                            inputs: inputs.len(),
                            parameters: params,
                        },
                    );
                    continue;
                }
            };
            project.entries.insert(key, entry);
        }
        project
    }
}

/// Return lexical spans and checker diagnostics at physical source positions.
#[wasm_bindgen]
pub fn analyze(
    source: &str,
    functions: bool,
    index: Option<String>,
    cursor_line: Option<usize>,
) -> Result<String, JsError> {
    let kind = if functions {
        FileKind::Function
    } else {
        FileKind::Command
    };
    let project = index
        .as_deref()
        .map(serde_json::from_str::<Index>)
        .transpose()?
        .map(Project::from);
    let service::Analysis {
        spans,
        errors,
        registries,
    } = service::analyze_at(kind, source, project.as_ref(), cursor_line);
    let tokens = spans
        .into_iter()
        .map(|span| Token {
            role: span.role,
            text: span.text,
            line: span.start.line,
            column: span.start.column,
            end: span.end,
            statement: span.statement,
        })
        .collect();
    let diagnostics = errors
        .into_iter()
        .map(|error| Diagnostic {
            code: error.code,
            message: error.message,
            line: error.at.line,
            column: error.at.column,
        })
        .collect();
    Ok(serde_json::to_string(&Analysis {
        tokens,
        diagnostics,
        registries: registries.map(|names| Registries {
            graphs: names.graphs,
            sources: names.sources,
        }),
    })?)
}
