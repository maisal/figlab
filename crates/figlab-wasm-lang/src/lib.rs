//! Language worker entry point. This module has no array store or interpreter.

use figlab_lang::{parser::FileKind, service};
use serde::Serialize;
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
}

/// Return lexical spans and checker diagnostics at physical source positions.
#[wasm_bindgen]
pub fn analyze(source: &str, functions: bool) -> Result<String, JsError> {
    let kind = if functions {
        FileKind::Function
    } else {
        FileKind::Command
    };
    let (spans, errors) = service::analyze(kind, source);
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
    })?)
}
