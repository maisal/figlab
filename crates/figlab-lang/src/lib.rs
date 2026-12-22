//! The figlab command language: lexing, parsing, checking, and canonical
//! formatting.
//!
//! The language is defined by docs/language.md and spec/commands.json.

pub mod checker;
pub mod help;
pub mod lexer;
pub mod parser;

pub use parser::format;
