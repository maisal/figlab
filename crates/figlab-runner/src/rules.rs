//! Check literal forms before checking the execution subset (language.md 8).

use crate::RunError;
use figlab_graph::Length;
use figlab_lang::{
    lexer::{Position, Token, TokenKind},
    parser::{Argument, ExprId, ExprKind, NamedValue, Parsed},
};
use std::collections::BTreeSet;

struct Rule {
    name: &'static str,
    required: bool,
    vs: bool,
    parent: bool,
    types: &'static [&'static str],
    values: &'static [&'static str],
    default: Option<&'static str>,
    min: Option<f64>,
    max: Option<f64>,
    of: &'static [&'static str],
}

pub(crate) struct Command {
    name: &'static str,
    args: &'static [Rule],
    options: &'static [Rule],
}

include!(concat!(env!("OUT_DIR"), "/rules.rs"));

pub(crate) fn summary(code: &str) -> &'static str {
    MESSAGES
        .iter()
        .find(|(id, _)| *id == code)
        .map_or("command failed", |(_, text)| text)
}

impl Command {
    fn option(&self, key: &str) -> Option<&Rule> {
        self.options.iter().find(|field| field.name == key)
    }

    pub(crate) fn matches_prefixes(&self, args: &[Argument<'_>]) -> bool {
        args.iter()
            .zip(self.args)
            .all(|(arg, rule)| arg.vs.is_some() == rule.vs)
    }

    pub(crate) fn default(&self, key: &str) -> Option<&'static str> {
        self.option(key)?.default
    }
}

pub(crate) fn check(
    file: &Parsed<'_>,
    name: Token<'_>,
    args: &[Argument<'_>],
    options: &[NamedValue<'_>],
) -> Result<&'static Command, RunError> {
    let command = COMMANDS
        .iter()
        .find(|c| c.name == name.text)
        .expect("the parser uses the same command table");
    let required = command.args.iter().filter(|field| field.required).count();
    if !(required..=command.args.len()).contains(&args.len()) {
        let expected = if required == command.args.len() {
            required.to_string()
        } else {
            format!("{required} to {}", command.args.len())
        };
        return Err(RunError::new(
            "E4003",
            name.start,
            format!(
                "'{}' takes {expected} positional arguments, found {}",
                name.text,
                args.len()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for option in options {
        let key = option.name;
        if command.option(key.text).is_none() {
            return Err(RunError::new(
                "E4001",
                key.start,
                format!("unknown option '{}' for '{}'", key.text, name.text),
            ));
        }
        if !seen.insert(key.text) {
            return Err(RunError::new(
                "E4002",
                key.start,
                format!("option '{}' is given twice", key.text),
            ));
        }
    }
    for field in command.options {
        if field.required && !seen.contains(field.name) {
            return Err(RunError::new(
                "E4006",
                name.start,
                format!("'{}' needs the option '{}'", name.text, field.name),
            ));
        }
    }
    for (arg, rule) in args.iter().zip(command.args) {
        rule.check(file, arg.value)?;
    }
    for option in options {
        command
            .option(option.name.text)
            .unwrap()
            .check(file, option.value)?;
    }
    Ok(command)
}

impl Rule {
    fn accepts(&self, kind: &str) -> bool {
        self.types.contains(&kind)
    }

    fn invalid(&self, at: Position) -> RunError {
        RunError::new("E4005", at, format!("invalid value for '{}'", self.name))
    }

    fn mismatch(&self, at: Position) -> RunError {
        RunError::new(
            "E4004",
            at,
            format!("expected {} for '{}'", self.types.join(" or "), self.name),
        )
    }

    fn number(&self, at: Position, n: f64) -> Result<(), RunError> {
        if !self.accepts("integer") && !self.accepts("number") {
            return Err(self.mismatch(at));
        }
        if (self.accepts("integer") && n.fract() != 0.0)
            || self.min.is_some_and(|min| n.is_nan() || n < min)
            || self.max.is_some_and(|max| n.is_nan() || n > max)
        {
            return Err(self.invalid(at));
        }
        Ok(())
    }

    // Check only values known from the syntax. Names and computed values
    // need no lookup here, even for commands the runner does not support.
    fn check(&self, file: &Parsed<'_>, id: ExprId) -> Result<(), RunError> {
        let at = file[id].start;
        match &file[id].kind {
            ExprKind::Parent if !self.parent => {
                return Err(RunError::new(
                    "E4008",
                    at,
                    "`..` can only be an argument of `cd`",
                ));
            }
            ExprKind::Literal(t) => match t.kind {
                TokenKind::Number => return self.number(at, t.text.parse().unwrap()),
                TokenKind::Word if self.accepts("bool") && matches!(t.text, "true" | "false") => {}
                TokenKind::Word => {
                    let number = match t.text {
                        "true" => 1.0,
                        "false" => 0.0,
                        "pi" => std::f64::consts::PI,
                        "inf" => f64::INFINITY,
                        _ => f64::NAN,
                    };
                    return self.number(at, number);
                }
                TokenKind::String if self.accepts("string") => {}
                TokenKind::Length if self.accepts("length") => {
                    Length::try_from(t.text.to_owned()).map_err(|_| self.invalid(at))?;
                }
                TokenKind::Color if self.accepts("color") => {}
                _ => return Err(self.mismatch(at)),
            },
            ExprKind::Unary { op, value } if op.text == "-" => {
                if let ExprKind::Literal(token) = file[*value].kind
                    && token.kind == TokenKind::Number
                {
                    return self.number(at, -token.text.parse::<f64>().unwrap());
                }
            }
            ExprKind::Ref(path) if self.accepts("enum") || self.accepts("color") => {
                let words = if self.accepts("enum") {
                    self.values
                } else {
                    COLORS
                };
                if path.len() != 1 || !words.contains(&path[0].text) {
                    return Err(self.invalid(at));
                }
            }
            ExprKind::List(items) => {
                if !self.accepts("list") {
                    return Err(self.mismatch(at));
                }
                for &item in items {
                    self.element(file, item)?;
                }
            }
            ExprKind::Record(fields) => {
                if !self.accepts("record") {
                    return Err(self.mismatch(at));
                }
                for field in fields {
                    self.element(file, field.value)?;
                }
            }
            ExprKind::Range { .. } if !self.accepts("range") => return Err(self.mismatch(at)),
            _ => {}
        }
        Ok(())
    }

    fn element(&self, file: &Parsed<'_>, id: ExprId) -> Result<(), RunError> {
        let item = Rule {
            types: self.of,
            of: &[],
            ..*self
        };
        item.check(file, id)
    }
}
