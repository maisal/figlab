//! Check command arguments against spec/commands.json without running a file.

pub mod semantic;

use crate::{
    lexer::{Position, Token, TokenKind},
    parser::{Argument, ExprId, ExprKind, NamedValue, Parsed, Statement, StatementKind},
};
use figlab_graph::Length;
use std::collections::BTreeSet;

mod replay;

/// An argument or command error, with the original physical position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    /// Stable code from spec/errors.json.
    pub code: &'static str,
    /// First character of the offending token.
    pub at: Position,
    /// English description without the location and code.
    pub message: String,
}

impl CommandError {
    pub(crate) fn new(code: &'static str, at: Position, message: impl Into<String>) -> Self {
        Self {
            code,
            at,
            message: message.into(),
        }
    }
}

/// Check command arguments and definition names, including each loop body once.
/// Returns semantic errors in source order. The parser's own diagnostics
/// remain in [`Parsed::errors`]. No project data or file access is needed.
pub fn check_commands(file: &Parsed<'_>) -> Vec<CommandError> {
    let mut errors = Vec::new();
    statements(file, &file.statements, false, &mut errors);
    errors.sort_by_key(|e| e.at);
    errors
}

fn statements(
    file: &Parsed<'_>,
    block: &[Statement<'_>],
    in_loop: bool,
    errors: &mut Vec<CommandError>,
) {
    for statement in block {
        match &statement.kind {
            StatementKind::Define { target, .. } => definition(target, errors),
            StatementKind::For { variable, body, .. } => {
                definition(std::slice::from_ref(variable), errors);
                statements(file, body, true, errors);
            }
            StatementKind::Command {
                name,
                args,
                options,
            } => {
                if in_loop && name.text == "cd" {
                    errors.push(CommandError::new(
                        "E4007",
                        name.start,
                        "`cd` cannot be used in the body of a `for`",
                    ));
                }
                let command = arguments(file, *name, args, options, Mode::Check(errors))
                    .expect("collecting errors always continues");
                command.check_forms(file, args, errors);
                for option in options {
                    match (name.text, option.name.text, &file[option.value].kind) {
                        ("fit", "into", ExprKind::Ref(path)) => definition(path, errors),
                        ("load", "into", ExprKind::Ref(path))
                            if path.len() > 1 || path[0].text != "root" =>
                        {
                            definition(path, errors)
                        }
                        ("load", "names", ExprKind::List(names)) => {
                            for &id in names {
                                if let ExprKind::Ref(path) = &file[id].kind {
                                    definition(path, errors);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

// The leading root in an absolute path refers to the top folder. It is
// reserved when used by itself as the name of a new object.
fn definition(path: &[Token<'_>], errors: &mut Vec<CommandError>) {
    for (i, part) in path.iter().enumerate() {
        if i == 0 && path.len() > 1 && part.text == "root" {
            continue;
        }
        if figlab_core::names::is_reserved(part.text) || lookup(part.text).is_some() {
            errors.push(CommandError::new(
                "E3004",
                part.start,
                format!("'{}' is a reserved word or a command name", part.text),
            ));
        }
    }
}

// The runner stops at the first error. Static checking keeps independent
// errors, even when they occur in the same statement (language.md 8).
enum Mode<'a> {
    Run,
    Check(&'a mut Vec<CommandError>),
}

impl Mode<'_> {
    fn emit(&mut self, error: CommandError) -> Result<(), CommandError> {
        match self {
            Self::Run => Err(error),
            Self::Check(errors) => {
                errors.push(error);
                Ok(())
            }
        }
    }
}

struct Rule {
    name: &'static str,
    dims: &'static [usize],
    required: bool,
    vs: bool,
    parent: bool,
    index: bool,
    types: &'static [&'static str],
    values: &'static [&'static str],
    default: Option<&'static str>,
    min: Option<f64>,
    max: Option<f64>,
    of: &'static [&'static str],
}

/// Command metadata from the same table the parser uses.
pub struct Command {
    name: &'static str,
    args: &'static [Rule],
    options: &'static [Rule],
}

include!(concat!(env!("OUT_DIR"), "/rules.rs"));

/// Resolve a color name from the command table to its RGB literal.
pub fn named_color(name: &str) -> Option<&'static str> {
    COLORS
        .iter()
        .position(|&value| value == name)
        .map(|i| RGB[i])
}

pub use replay::number as literal_number;

pub(crate) fn lookup(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

impl Command {
    pub(crate) fn option_index(&self, key: &str) -> Option<usize> {
        self.options.iter().position(|field| field.name == key)
    }

    fn option(&self, key: &str) -> Option<&Rule> {
        Some(&self.options[self.option_index(key)?])
    }

    /// Whether each supplied argument uses the prefix specified by the table.
    pub fn matches_prefixes(&self, args: &[Argument<'_>]) -> bool {
        args.iter()
            .zip(self.args)
            .all(|(arg, rule)| arg.vs.is_some() == rule.vs)
    }

    // M2 treats unsupported positional forms as E5011 during execution.
    // Static checking compares the form to the whole language table.
    fn check_forms(
        &self,
        file: &Parsed<'_>,
        args: &[Argument<'_>],
        errors: &mut Vec<CommandError>,
    ) {
        for (arg, rule) in args.iter().zip(self.args) {
            // The shared argument check already covers the full topic form.
            if rule.accepts("topic") {
                continue;
            }
            let expr = &file[arg.value];
            if matches!(self.name, "mkdir" | "mv")
                && rule.accepts("name")
                && let ExprKind::Ref(path) = &expr.kind
            {
                definition(path, errors);
            }
            if rule.missing_vs(arg) {
                // Report the entire expected form once, even if the
                // unprefixed value also has a wrong type or an index.
                let index = if rule.index { "" } else { " without an index" };
                errors.push(CommandError::new(
                    "E4004",
                    expr.start,
                    format!(
                        "expected `vs` followed by {}{index} for '{}'",
                        rule.types.join(" or "),
                        rule.name
                    ),
                ));
                continue;
            }
            if let Some(prefix) = arg.vs
                && !rule.vs
            {
                errors.push(CommandError::new(
                    "E4004",
                    prefix.start,
                    "expected an unprefixed argument, found `vs`",
                ));
            }
            if matches!(expr.kind, ExprKind::Index { .. }) && !rule.index {
                errors.push(CommandError::new(
                    "E4004",
                    expr.start,
                    format!(
                        "expected {} without an index, found an indexed argument",
                        rule.name
                    ),
                ));
            }
            if rule.accepts("string") && matches!(expr.kind, ExprKind::Ref(_)) {
                errors.push(CommandError::new(
                    "E4004",
                    expr.start,
                    "expected a string or a parenthesized expression, found a name",
                ));
            }
        }
    }

    /// The default value of an option in command-language spelling.
    pub fn default(&self, key: &str) -> Option<&'static str> {
        self.option(key)?.default
    }
}

/// Check one parsed command up to the first error in execution order
/// (spec.md 6.7.1). The runner checks unsupported forms after this step.
///
/// # Panics
///
/// Pass the name, arguments and options of a single [`StatementKind::Command`]
/// from `file`. An unknown command or an invalid expression ID can panic.
pub fn check_arguments(
    file: &Parsed<'_>,
    name: Token<'_>,
    args: &[Argument<'_>],
    options: &[NamedValue<'_>],
) -> Result<&'static Command, CommandError> {
    arguments(file, name, args, options, Mode::Run)
}

fn arguments(
    file: &Parsed<'_>,
    name: Token<'_>,
    args: &[Argument<'_>],
    options: &[NamedValue<'_>],
    mut mode: Mode<'_>,
) -> Result<&'static Command, CommandError> {
    let command = lookup(name.text).expect("the parser uses the same command table");
    let required = command.args.iter().filter(|field| field.required).count();
    if !(required..=command.args.len()).contains(&args.len()) {
        let expected = if required == command.args.len() {
            required.to_string()
        } else {
            format!("{required} to {}", command.args.len())
        };
        mode.emit(CommandError::new(
            "E4003",
            name.start,
            format!(
                "'{}' takes {expected} positional arguments, found {}",
                name.text,
                args.len()
            ),
        ))?;
    }
    let mut seen = BTreeSet::new();
    for option in options {
        let key = option.name;
        if command.option(key.text).is_none() {
            mode.emit(CommandError::new(
                "E4001",
                key.start,
                format!("unknown option '{}' for '{}'", key.text, name.text),
            ))?;
        } else if !seen.insert(key.text) {
            mode.emit(CommandError::new(
                "E4002",
                key.start,
                format!("option '{}' is given twice", key.text),
            ))?;
        }
    }
    for field in command.options {
        if field.required && !seen.contains(field.name) {
            mode.emit(CommandError::new(
                "E4006",
                name.start,
                format!("'{}' needs the option '{}'", name.text, field.name),
            ))?;
        }
    }
    for (i, arg) in args.iter().enumerate() {
        if matches!(file[arg.value].kind, ExprKind::Parent) {
            if !command.args.iter().any(|rule| rule.parent) {
                mode.emit(CommandError::new(
                    "E4008",
                    file[arg.value].start,
                    "`..` can only be an argument of `cd`",
                ))?;
            }
        } else if let Some(rule) = command.args.get(i) {
            if rule.accepts("topic") {
                let expr = &file[arg.value];
                if arg.vs.is_some() || !matches!(&expr.kind, ExprKind::Ref(path) if path.len() == 1)
                {
                    mode.emit(CommandError::new(
                        "E4004",
                        arg.vs.map_or(expr.start, |prefix| prefix.start),
                        "expected a single help topic name without a prefix",
                    ))?;
                }
            } else if !(matches!(mode, Mode::Check(_)) && rule.missing_vs(arg)) {
                rule.check(file, arg.value, &mut mode)?;
            }
        }
    }
    for option in options {
        if let Some(rule) = command.option(option.name.text) {
            let value = &file[option.value];
            if replay::wrong_form(name.text, rule, &value.kind) {
                mode.emit(rule.mismatch(value.start))?;
            } else {
                rule.check(file, option.value, &mut mode)?;
            }
        }
    }
    replay::check(file, name, args, options, &mut mode)?;
    Ok(command)
}

fn numeric_word(text: &str) -> f64 {
    match text {
        "true" => 1.0,
        "false" => 0.0,
        "pi" => std::f64::consts::PI,
        "inf" => f64::INFINITY,
        _ => f64::NAN,
    }
}

impl Rule {
    fn missing_vs(&self, arg: &Argument<'_>) -> bool {
        self.vs && arg.vs.is_none()
    }

    fn accepts(&self, kind: &str) -> bool {
        self.types.contains(&kind)
    }

    fn invalid(&self, at: Position) -> CommandError {
        CommandError::new("E4005", at, format!("invalid value for '{}'", self.name))
    }

    fn mismatch(&self, at: Position) -> CommandError {
        CommandError::new(
            "E4004",
            at,
            format!("expected {} for '{}'", self.types.join(" or "), self.name),
        )
    }

    fn number(&self, mode: &mut Mode<'_>, at: Position, n: f64) -> Result<(), CommandError> {
        if !self.accepts("integer") && !self.accepts("number") {
            return mode.emit(self.mismatch(at));
        }
        if (self.accepts("integer") && n.fract() != 0.0)
            || self.min.is_some_and(|min| n.is_nan() || n < min)
            || self.max.is_some_and(|max| n.is_nan() || n > max)
        {
            return mode.emit(self.invalid(at));
        }
        Ok(())
    }

    // Check only values known from the syntax. Names and computed values
    // need no lookup here, even for commands the runner does not support.
    fn check(
        &self,
        file: &Parsed<'_>,
        id: ExprId,
        mode: &mut Mode<'_>,
    ) -> Result<(), CommandError> {
        let at = file[id].start;
        match &file[id].kind {
            ExprKind::Literal(t) => match t.kind {
                TokenKind::Number => return self.number(mode, at, t.text.parse().unwrap()),
                TokenKind::Word if self.accepts("bool") && matches!(t.text, "true" | "false") => {}
                TokenKind::Word => {
                    return self.number(mode, at, numeric_word(t.text));
                }
                TokenKind::String if self.accepts("string") => {}
                TokenKind::Length if self.accepts("length") => {
                    if Length::try_from(t.text.to_owned()).is_err() {
                        return mode.emit(self.invalid(at));
                    }
                }
                TokenKind::Color if self.accepts("color") => {}
                _ => return mode.emit(self.mismatch(at)),
            },
            ExprKind::Unary { op, value } if op.text == "-" => {
                if let ExprKind::Literal(token) = file[*value].kind {
                    let number = match token.kind {
                        TokenKind::Number => token.text.parse::<f64>().unwrap(),
                        TokenKind::Word if matches!(mode, Mode::Check(_)) => {
                            numeric_word(token.text)
                        }
                        _ => return Ok(()),
                    };
                    return self.number(mode, at, -number);
                }
            }
            ExprKind::Ref(path) if self.accepts("enum") || self.accepts("color") => {
                let words = if self.accepts("enum") {
                    self.values
                } else {
                    COLORS
                };
                if path.len() != 1 || !words.contains(&path[0].text) {
                    return mode.emit(self.invalid(at));
                }
            }
            // An option that starts with [ is parsed as a list, including
            // array expressions (language.md 3.1). Its element types depend
            // on the array expression checker.
            ExprKind::List(_) if self.accepts("array") && matches!(mode, Mode::Check(_)) => {}
            ExprKind::List(items) => {
                if !self.accepts("list") {
                    return mode.emit(self.mismatch(at));
                }
                for &item in items {
                    self.element(file, item, mode)?;
                }
            }
            ExprKind::Record(fields) => {
                if !self.accepts("record") {
                    return mode.emit(self.mismatch(at));
                }
                for field in fields {
                    self.element(file, field.value, mode)?;
                }
            }
            ExprKind::Range { .. } if !self.accepts("range") => {
                return mode.emit(self.mismatch(at));
            }
            ExprKind::Ref(_)
                if matches!(mode, Mode::Check(_))
                    && self.types.iter().all(|ty| {
                        matches!(*ty, "length" | "record" | "list" | "range" | "bool")
                    }) =>
            {
                return mode.emit(self.mismatch(at));
            }
            _ => {}
        }
        Ok(())
    }

    fn element(
        &self,
        file: &Parsed<'_>,
        id: ExprId,
        mode: &mut Mode<'_>,
    ) -> Result<(), CommandError> {
        let item = Rule {
            types: self.of,
            of: &[],
            ..*self
        };
        item.check(file, id, mode)
    }
}
