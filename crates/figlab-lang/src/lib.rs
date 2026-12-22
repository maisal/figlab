//! The figlab command language: lexing, parsing, checking, and canonical
//! formatting.
//!
//! The language is defined by docs/language.md and spec/commands.json.

pub mod checker;
pub mod functions;
pub mod help;
pub mod lexer;
pub mod parser;
pub mod service;

pub use parser::format;

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

/// Return the same short diagnostic for the CLI, editor and compute worker.
pub fn error_summary(code: &str) -> &'static str {
    MESSAGES
        .iter()
        .find(|(id, _)| *id == code)
        .map_or("command failed", |(_, text)| text)
}
