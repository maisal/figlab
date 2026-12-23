//! Built-ins on evaluated expression values. Name and folder lookups live
//! in the interpreter because they need the original reference.

use crate::{RunError, eval::Value};
use figlab_core::{
    aggregate::AggregateError,
    array::Coordinates,
    data::{Array as Data, WriteError},
    math::Function,
    shaped::{self, Shape},
};
use figlab_lang::{
    functions::{Parameter, builtin_parameters},
    lexer::{Position, Token, parse_number},
    parser::format_number,
};

#[cfg(test)]
mod tests;
mod textcells;

/// One evaluated argument in source order.
pub struct Argument<'a> {
    /// Set for arguments such as `step=...`.
    pub name: Option<Token<'a>>,
    /// First token of the argument expression.
    pub at: Position,
    /// Result of evaluating the expression.
    pub value: Value,
}

pub(super) fn wrong(name: Token<'_>, reason: &str) -> RunError {
    RunError::new(
        "E4010",
        name.start,
        format!("wrong arguments for '{}': {reason}", name.text),
    )
}

fn memory(name: Token<'_>) -> RunError {
    RunError::new(
        "E5011",
        name.start,
        format!(
            "this build cannot run '{}' within the memory budget",
            name.text
        ),
    )
}

fn check(name: Token<'_>, param: &Parameter, arg: &Argument<'_>) -> Result<(), RunError> {
    use Value::*;
    match (param.kind, &arg.value) {
        ("array", Array(a))
            if !param.dims.is_empty() && !param.dims.contains(&a.shape().dimensions()) =>
        {
            Err(wrong(
                name,
                &format!("invalid number of dimensions for '{}'", param.name),
            ))
        }
        ("integer", Number(n)) if !n.is_finite() || *n < 0.0 || n.trunc() != *n => Err(wrong(
            name,
            &format!("'{}' needs a nonnegative integer", param.name),
        )),
        ("integer" | "number", Number(_))
        | ("string", Text(_))
        | ("array", Array(_))
        | ("value", Array(_) | Number(_)) => Ok(()),
        _ => Err(RunError::new(
            "E4004",
            arg.at,
            format!(
                "'{}' expects {} for '{}'",
                name.text, param.kind, param.name
            ),
        )),
    }
}

// Validate the call before visiting any argument expressions. The same
// mapping puts the evaluated arguments in signature order.
pub(super) struct Layout {
    params: &'static [Parameter],
    slots: Vec<usize>,
}

pub(super) fn layout<'a>(
    name: Token<'_>,
    keys: impl Iterator<Item = Option<Token<'a>>>,
) -> Result<Layout, RunError> {
    let params = builtin_parameters(name.text).ok_or_else(|| {
        RunError::new(
            "E3001",
            name.start,
            format!("undefined function '{}'", name.text),
        )
    })?;
    let mut slots = Vec::with_capacity(params.len());
    let mut named = false;
    for (i, key) in keys.enumerate() {
        let slot = match key {
            Some(key) => {
                named = true;
                params
                    .iter()
                    .position(|p| p.named && p.name == key.text)
                    .ok_or_else(|| wrong(name, &format!("unknown named argument '{}'", key.text)))?
            }
            None if !named && params.get(i).is_some_and(|p| !p.named) => i,
            _ => return Err(wrong(name, "unexpected positional argument")),
        };
        let param = &params[slot];
        if slots.contains(&slot) {
            return Err(wrong(name, &format!("'{}' is given twice", param.name)));
        }
        slots.push(slot);
    }
    for (i, param) in params.iter().enumerate() {
        if !param.optional && !slots.contains(&i) {
            return Err(wrong(name, &format!("missing '{}'", param.name)));
        }
    }
    Ok(Layout { params, slots })
}

fn bind(name: Token<'_>, args: Vec<Argument<'_>>) -> Result<Vec<Option<Value>>, RunError> {
    let Layout { params, slots } = layout(name, args.iter().map(|a| a.name))?;
    let mut values: Vec<_> = params
        .iter()
        .map(|p| p.default.map(Value::Number))
        .collect();
    for (arg, slot) in args.into_iter().zip(slots) {
        check(name, &params[slot], &arg)?;
        values[slot] = Some(arg.value);
    }
    Ok(values)
}

/// Evaluate a built-in after the caller has accounted for live data in the budget.
pub fn call(name: Token<'_>, args: Vec<Argument<'_>>, budget: usize) -> Result<Value, RunError> {
    use Value::*;
    let at = args.first().map_or(name.start, |a| a.at);
    let mut values = bind(name, args)?;
    let failure = |e: WriteError| match e {
        WriteError::TypeMismatch => RunError::new("E4004", at, "expected a numeric array"),
        WriteError::Index(_) => RunError::new("E4004", at, "the requested coordinates are not set"),
        _ => memory(name),
    };
    let aggregate = |e: AggregateError| match e {
        AggregateError::ZeroBins => wrong(name, "bins must be positive"),
        AggregateError::NoFiniteSamples => wrong(name, "no finite samples"),
        AggregateError::InvalidRange => wrong(name, "cannot represent these bins"),
        AggregateError::TypeMismatch if name.text == "count" => {
            RunError::new("E4004", at, "expected a string array")
        }
        AggregateError::TypeMismatch => failure(WriteError::TypeMismatch),
        AggregateError::TooLarge => memory(name),
    };

    let result = match (name.text, values.as_mut_slice()) {
        ("num", [Some(Text(text))]) => Number(parse_number(text).ok_or_else(|| {
            let end = text.floor_char_boundary(80);
            let suffix = if end == text.len() { "" } else { "…" };
            RunError::new(
                "E5008",
                at,
                format!("cannot convert '{}{suffix}' to a number", &text[..end]),
            )
        })?),
        ("str", [Some(Number(x))]) => {
            let text = format_number(*x);
            if text.len() > budget {
                return Err(memory(name));
            }
            Text(text)
        }
        (
            "ramp",
            [
                Some(Number(n)),
                Some(Number(start)),
                Some(Number(step)),
                unit,
            ],
        ) => {
            let unit = match unit.take() {
                Some(Text(unit)) => unit,
                _ => String::new(),
            };
            let axis = Coordinates {
                start: *start,
                step: *step,
                unit,
            };
            // The argument already paid for this allocation. The axis now owns it.
            let available = budget.saturating_add(axis.unit.capacity());
            Array(Data::ramp(*n as usize, axis, available).map_err(|_| memory(name))?)
        }
        ("zeros", [Some(Number(n)), m]) => filled(name, *n, m, 0.0, budget)?,
        ("fill", [Some(Number(x)), Some(Number(n)), m]) => filled(name, *n, m, *x, budget)?,
        ("repeat", [Some(Array(w)), Some(Number(m))]) => {
            Array(w.repeat(*m as usize, budget).map_err(failure)?)
        }
        ("values", [Some(Array(w))]) => Array(w.without_coordinates()),
        ("xvalues" | "yvalues" | "index", [Some(Array(w))]) => {
            let axis = match name.text {
                "xvalues" => Some(0),
                "yvalues" => Some(1),
                _ => None,
            };
            Array(w.axis_values(axis, budget).map_err(failure)?)
        }
        ("sum", [Some(Array(w))]) => Number(w.sum().map_err(failure)?),
        ("max", [Some(Array(w))]) => Number(w.max().map_err(failure)?),
        ("count", [Some(Array(w))]) => Array(w.count(budget).map_err(aggregate)?),
        ("textcells", [Some(Array(w))]) => Array(textcells::decode(name, at, w, budget)?),
        ("histogram", [Some(Array(w)), Some(Number(bins))]) => {
            Array(w.histogram(*bins as usize, budget).map_err(aggregate)?)
        }
        (key, [Some(value), rest @ ..]) => {
            let f = match (key, rest) {
                ("exp", []) => Function::Exp,
                ("ln", []) => Function::Ln,
                ("sqrt", []) => Function::Sqrt,
                ("sin", []) => Function::Sin,
                ("round", []) => Function::Round,
                ("trunc", []) => Function::Trunc,
                ("voigtpeak", [Some(Number(wg)), Some(Number(wl))]) => {
                    Function::VoigtPeak(*wg, *wl)
                }
                _ => return Err(wrong(name, "unsupported function signature")),
            };
            match value {
                Number(x) => Number(f.apply(*x)),
                Array(w) => Array(w.map_numbers(f, budget).map_err(failure)?),
                Text(_) => return Err(failure(WriteError::TypeMismatch)),
            }
        }
        _ => return Err(wrong(name, "unsupported function signature")),
    };
    Ok(result)
}

fn filled(
    name: Token<'_>,
    n: f64,
    m: &Option<Value>,
    x: f64,
    budget: usize,
) -> Result<Value, RunError> {
    let columns = n as usize;
    let shape = match m {
        Some(Value::Number(rows)) => Shape::Matrix {
            columns,
            rows: *rows as usize,
        },
        _ => Shape::Vector(columns),
    };
    let out = shaped::Array::filled(shape, x, budget).map_err(|_| memory(name))?;
    Ok(Value::Array(Data::from_expression(out, String::new())))
}
