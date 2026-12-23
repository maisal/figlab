//! Shared help for commands, functions and fit models (spec.md 6.8).
//! The public table never contains project data.

use crate::{
    lexer::{Diagnostic, Position, Token},
    parser::{Parsed, Statement, StatementKind},
};
use figlab_core::names::validate_name;
use std::{collections::BTreeMap, fmt};

/// One entry from the public command table.
#[derive(Debug)]
pub struct Entry {
    /// Case-sensitive lookup key.
    pub name: &'static str,
    /// Command, function or model.
    pub kind: &'static str,
    /// Plain text, including a final newline.
    pub text: &'static str,
    /// The complete object from commands.json.
    pub json: &'static str,
}

/// Built-ins in the same order as the published reference.
pub static BUILTINS: &[Entry] = include!(concat!(env!("OUT_DIR"), "/help.rs"));

/// Documentation of an input or parameter from a function file.
#[derive(Debug)]
pub struct Argument {
    /// Name in the function signature.
    pub name: String,
    /// None when the function has no comment for this name.
    pub doc: Option<String>,
}

/// Only the signature and adjacent documentation leave the function file.
#[derive(Debug)]
pub struct Function {
    /// Public name within this project.
    pub name: String,
    /// Lines about the function as a whole, in order.
    pub doc: String,
    /// Arguments before the vertical bar.
    pub inputs: Vec<Argument>,
    /// Arguments after the vertical bar.
    pub parameters: Vec<Argument>,
}

/// A plain-text or structured help response for a host.
#[derive(Debug)]
pub enum Page<'a> {
    /// The full index, including any functions in the current project.
    Index(&'a Catalog),
    /// A command, built-in function or fit model.
    Builtin(&'static Entry),
    /// A user function.
    User(&'a Function),
}

/// Project-local help. A new catalog shows just the built-ins.
#[derive(Default, Debug)]
pub struct Catalog {
    functions: BTreeMap<String, Function>,
}

impl Catalog {
    /// Add documentation from a parsed .figf file. Reject the entire file
    /// on an error. The function checker is responsible for the bodies.
    pub fn add_functions(&mut self, file: &Parsed<'_>) -> Result<(), Diagnostic> {
        if let Some(error) = file.errors.first() {
            return Err(*error);
        }
        let mut added = Self::default();
        for statement in &file.statements {
            if let Some(error) = added
                .add_definition(statement, |name| !self.functions.contains_key(name))
                .into_iter()
                .next()
            {
                return Err(error);
            }
        }
        self.functions.append(&mut added.functions);
        Ok(())
    }

    // Register a legal name before checking its arguments and comments. The
    // checker needs that name for recovery even if we cannot publish the help.
    pub(crate) fn add_definition<'a>(
        &mut self,
        statement: &Statement<'a>,
        register: impl FnOnce(&'a str) -> bool,
    ) -> Vec<Diagnostic> {
        let StatementKind::Function {
            name,
            inputs,
            parameters,
            documentation,
            ..
        } = &statement.kind
        else {
            return vec![Diagnostic {
                code: "E2010",
                at: statement.start,
            }];
        };
        let mut errors = Vec::new();
        if let Err(error) = check_function_name(*name) {
            errors.push(error);
        } else if self.functions.contains_key(name.text) || !register(name.text) {
            errors.push(Diagnostic {
                code: "E3014",
                at: name.start,
            });
        }
        if let Some(function) =
            Function::read(name.text, inputs, parameters, documentation, &mut errors)
        {
            self.functions.insert(name.text.to_owned(), function);
        }
        errors
    }

    /// List project functions in name order.
    pub fn functions(&self) -> impl Iterator<Item = &Function> {
        self.functions.values()
    }

    /// Look up a single exact name.
    pub fn lookup(&self, name: &str) -> Option<Page<'_>> {
        BUILTINS
            .iter()
            .find(|entry| entry.name == name)
            .map(Page::Builtin)
            .or_else(|| self.functions.get(name).map(Page::User))
    }
}

impl Function {
    fn read(
        name: &str,
        inputs: &[Token<'_>],
        parameters: &[Token<'_>],
        comments: &[(Position, &str)],
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Self> {
        let mut fields = BTreeMap::new();
        for token in inputs.iter().chain(parameters) {
            if let Err(error) = check_name(*token) {
                errors.push(error);
            }
            if fields.insert(token.text, None).is_some() {
                errors.push(Diagnostic {
                    code: "E3014",
                    at: token.start,
                });
            }
        }
        let mut lines = Vec::new();
        for &(position, comment) in comments {
            let Some(text) = comment.strip_prefix("///") else {
                continue;
            };
            let line = text.trim_start();
            if let Some((key, description)) = line.split_once(':')
                && key.starts_with(|c: char| c.is_ascii_alphabetic())
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                let prefix = &comment[..comment.len() - line.len()];
                let at = Position {
                    line: position.line,
                    column: position.column + prefix.chars().count(),
                };
                match fields.get_mut(key) {
                    None => errors.push(Diagnostic { code: "E3009", at }),
                    Some(Some(_)) => errors.push(Diagnostic { code: "E3010", at }),
                    Some(field) => *field = Some(description.trim().to_owned()),
                }
            } else {
                lines.push(line.trim_end());
            }
        }
        if !errors.is_empty() {
            return None;
        }
        let mut arguments = |tokens: &[Token<'_>]| {
            tokens
                .iter()
                .map(|token| Argument {
                    name: token.text.into(),
                    doc: fields.remove(token.text).unwrap(),
                })
                .collect()
        };
        Some(Self {
            name: name.into(),
            doc: lines.join("\n"),
            inputs: arguments(inputs),
            parameters: arguments(parameters),
        })
    }
}

pub(crate) fn check_function_name(name: Token<'_>) -> Result<(), Diagnostic> {
    check_name(name)?;
    if BUILTINS.iter().any(|entry| entry.name == name.text) {
        return Err(Diagnostic {
            code: "E3013",
            at: name.start,
        });
    }
    Ok(())
}

fn check_name(token: Token<'_>) -> Result<(), Diagnostic> {
    validate_name(token.text).map_err(|error| Diagnostic {
        code: error.code(),
        at: token.start,
    })
}

impl fmt::Display for Page<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(entry) => f.write_str(entry.text),
            Self::Index(catalog) => {
                for (kind, heading) in [
                    ("command", "Commands"),
                    ("function", "Functions"),
                    ("model", "Fit models"),
                ] {
                    writeln!(f, "{heading}")?;
                    let names = BUILTINS
                        .iter()
                        .filter(|e| e.kind == kind)
                        .map(|e| e.name)
                        .collect::<Vec<_>>();
                    writeln!(f, "  {}", names.join(", "))?;
                }
                if !catalog.functions.is_empty() {
                    writeln!(f, "User functions")?;
                    for function in catalog.functions() {
                        writeln!(f, "  {}", function.name)?;
                    }
                }
                Ok(())
            }
            Self::User(function) => {
                let names = |items: &[Argument]| {
                    items
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                write!(f, "fn {}({}", function.name, names(&function.inputs))?;
                if !function.parameters.is_empty() {
                    write!(f, " | {}", names(&function.parameters))?;
                }
                writeln!(f, ")")?;
                if !function.doc.is_empty() {
                    writeln!(f, "{}", function.doc)?;
                }
                for arg in function.inputs.iter().chain(&function.parameters) {
                    if let Some(doc) = &arg.doc {
                        writeln!(f, "  {}  {doc}", arg.name)?;
                    }
                }
                Ok(())
            }
        }
    }
}
