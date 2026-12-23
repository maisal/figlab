//! Evaluate the parsed tree in source order. Expressions can only read the
//! store. The final write belongs to the enclosing statement (language.md 5).

mod log;
mod operations;

use super::{
    Host, RunError,
    builtin::{self, Argument},
    error_summary,
};
use figlab_core::{
    data::{Array, ElementType, Stored, StoredPoint, TextValue, WriteError},
    names::{NameError, validate_name},
    shaped::{self, Selector},
    store::{OnConflict, Store, Variable},
};
use figlab_lang::{
    lexer::{Position, Token},
    parser::{ExprId, ExprKind, Parsed, Selection, Statement, StatementKind},
};

const LIMIT: usize = 2_000_000_000;
type Result<T> = std::result::Result<T, RunError>;

#[derive(Debug, Clone)]
pub(crate) enum Value {
    Number(f64),
    Text(String),
    Array(Array),
}

fn limit(at: Position) -> RunError {
    RunError::new(
        "E5011",
        at,
        "this build cannot run the expression within its memory budget",
    )
}

// Only a top-level read can be copied directly to the destination. An
// operator consumes a point as a language number.
enum Evaluated {
    Owned(Value),
    Reference(Array),
    Point(StoredPoint),
}

impl Evaluated {
    fn temporary_bytes(&self) -> usize {
        match self {
            Self::Owned(value) => value.bytes(),
            Self::Reference(_) | Self::Point(_) => 0,
        }
    }

    fn value(self, at: Position) -> Result<Value> {
        match self {
            Self::Owned(value) => Ok(value),
            Self::Reference(a) => Ok(Value::Array(a)),
            Self::Point(p) => p.number().map(Value::Number).map_err(|e| failure(at, e)),
        }
    }
}

fn failure(at: Position, error: impl Into<WriteError>) -> RunError {
    let Some(code) = error.into().code() else {
        return limit(at);
    };
    RunError::new(code, at, error_summary(code))
}

fn mismatch(at: Position) -> RunError {
    failure(at, WriteError::TypeMismatch)
}

fn path(parts: &[Token<'_>]) -> String {
    parts
        .iter()
        .map(|part| part.text)
        .collect::<Vec<_>>()
        .join(".")
}

// The store uses complete paths. Only a failed lookup needs a search for
// the first missing component, which can be on a continuation line.
fn missing(store: &Store, parts: &[Token<'_>], assignment: bool) -> RunError {
    let mut prefix = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            prefix.push('.');
        }
        prefix.push_str(part.text);
        if store.resolve(&prefix).is_err() {
            let code = if assignment && i + 1 == parts.len() {
                "E3007"
            } else {
                "E3001"
            };
            return RunError::new(
                code,
                part.start,
                format!("{} '{}'", error_summary(code), part.text),
            );
        }
    }
    // A folder in a value position.
    mismatch(parts[0].start)
}

fn reference(store: &Store, parts: &[Token<'_>], budget: usize) -> Result<Value> {
    let key = path(parts);
    if let Ok(array) = store.data(&key) {
        return Ok(Value::Array(array.clone()));
    }
    match store.variable(&key) {
        Ok(Variable::Number(value)) => Ok(Value::Number(*value)),
        Ok(Variable::Text(text)) => {
            let mut copy = String::new();
            if text.len() > budget || copy.try_reserve_exact(text.len()).is_err() {
                return Err(limit(parts[0].start));
            }
            copy.push_str(text);
            Ok(Value::Text(copy))
        }
        Err(_) => Err(missing(store, parts, false)),
    }
}

// Shared samples cost nothing to look up, but each persistent name
// reserves room for a later write. Replacing a name releases its charge.
fn check_definition(
    store: &Store,
    key: &str,
    array: &Array,
    budget: usize,
    at: Position,
) -> Result<()> {
    let bytes = |a: &Array| a.bytes().saturating_add(a.unit().len());
    let released = store.data(key).map_or(0, bytes);
    if bytes(array) > budget.saturating_add(released) {
        return Err(limit(at));
    }
    Ok(())
}

pub(super) fn statement(
    store: &mut Store,
    file: &Parsed<'_>,
    statement: &Statement<'_>,
    host: &mut impl Host,
) -> Result<()> {
    let mut budget = LIMIT.saturating_sub(store.value_bytes());
    match &statement.kind {
        StatementKind::Evaluate(id) => {
            host.log(&evaluate(store, file, *id, budget)?);
            Ok(())
        }
        StatementKind::Define {
            keyword,
            target,
            value,
        } => {
            for (i, part) in target.iter().enumerate() {
                if i == 0 && target.len() > 1 && part.text == "root" {
                    continue;
                }
                validate_name(part.text).map_err(|error| failure(part.start, error))?;
            }
            let key = path(target);
            let rhs = evaluate(store, file, *value, budget)?;
            let policy = OnConflict::Replace;
            let result = match (keyword.text, rhs) {
                ("let", Value::Number(n)) => store
                    .insert_variable(&key, Variable::Number(n), policy)
                    .map_err(WriteError::from),
                ("let", Value::Text(s)) => store
                    .insert_variable(&key, Variable::Text(s), policy)
                    .map_err(WriteError::from),
                ("array", Value::Array(a)) => {
                    check_definition(store, &key, &a, budget, file[*value].start)?;
                    store.insert_array(&key, a, policy)
                }
                _ => return Err(mismatch(file[*value].start)),
            };
            result.map_err(|error| match error {
                WriteError::Name(NameError::Undefined(_)) => missing(store, target, false),
                _ => failure(target.last().unwrap().start, error),
            })
        }
        StatementKind::Assign { target, op, value } => {
            let at = file[*target].start;
            let (base, selection) = match &file[*target].kind {
                ExprKind::Index { base, selections } => (*base, Some(selections)),
                _ => (*target, None),
            };
            let ExprKind::Ref(parts) = &file[base].kind else {
                unreachable!("parser validated assignment target")
            };
            let key = path(parts);
            if store.resolve(&key).is_err() {
                return Err(missing(store, parts, true));
            }
            let element = store.data(&key).ok().map(|a| a.samples().element_type());
            if element.is_none() && (selection.is_some() || store.variable(&key).is_err()) {
                return Err(mismatch(at));
            }
            let indices = selection
                .map(|s| selectors(file, s, |id| evaluate(store, file, id, budget)))
                .transpose()?;
            // Read a compound target once. Its indices and all operands see
            // the same snapshot, even if two slices overlap.
            let left = if op.text == "=" {
                None
            } else {
                let old = reference(store, parts, budget)?;
                let old = match &indices {
                    Some(s) => old.read(at, s, budget)?,
                    None => match old {
                        Value::Array(a) => Evaluated::Reference(a),
                        other => Evaluated::Owned(other),
                    },
                };
                budget = budget
                    .checked_sub(old.temporary_bytes())
                    .ok_or_else(|| limit(at))?;
                Some(old.value(at)?)
            };
            let rhs = operand(store, file, *value, budget)?;
            budget = budget
                .checked_sub(rhs.temporary_bytes())
                .ok_or_else(|| limit(at))?;
            let mut rhs = match rhs {
                Evaluated::Point(point)
                    if left.is_none()
                        && element
                            .is_some_and(|kind| kind.accepts_stored(point.element_type())) =>
                {
                    return store
                        .assign_stored(&key, indices.as_deref(), &Stored::Point(point), budget)
                        .map_err(|error| failure(at, error));
                }
                other => other.value(file[*value].start)?,
            };
            if let Some(left) = left {
                rhs = left.binary(*op, rhs, budget)?;
                budget = LIMIT
                    .saturating_sub(store.value_bytes())
                    .saturating_sub(rhs.bytes());
            }
            let result = match (element, indices, rhs) {
                (None, _, Value::Number(n)) => store.assign_variable(&key, Variable::Number(n)),
                (None, _, Value::Text(s)) => store.assign_variable(&key, Variable::Text(s)),
                (None, _, _) => return Err(mismatch(at)),
                (Some(kind), None, Value::Array(a)) if kind == a.samples().element_type() => {
                    store.assign_array(&key, &a)
                }
                (Some(ElementType::Text), indices, value) => {
                    let text = match value {
                        Value::Text(s) => TextValue::Scalar(s),
                        Value::Array(a) => TextValue::Array(a),
                        Value::Number(_) => return Err(mismatch(at)),
                    };
                    store.assign_text(&key, indices.as_deref(), &text, budget)
                }
                (Some(kind), indices, Value::Array(a))
                    if kind.accepts_stored(a.samples().element_type()) =>
                {
                    store.assign_stored(&key, indices.as_deref(), &Stored::Array(a), budget)
                }
                (Some(_), indices, rhs) => {
                    let numbers = rhs.numbers(at, &mut budget)?;
                    match indices {
                        Some(s) => store.assign_slice(&key, &s, &numbers, budget),
                        None => store.assign_numbers(&key, &numbers, budget),
                    }
                }
            };
            result.map_err(|error| failure(at, error))
        }
        _ => Err(RunError::new(
            "E5011",
            statement.start,
            "this build cannot run this statement",
        )),
    }
}

fn bounds(file: &Parsed<'_>, id: ExprId) -> [Option<ExprId>; 2] {
    match file[id].kind {
        ExprKind::Range { first, last } => [first, last],
        _ => [Some(id), None],
    }
}

fn selectors(
    file: &Parsed<'_>,
    selections: &[Selection<'_>],
    mut value: impl FnMut(ExprId) -> Result<Value>,
) -> Result<Vec<Selector>> {
    let mut number = |id| match value(id)? {
        Value::Number(n) => Ok(n),
        _ => Err(mismatch(file[id].start)),
    };
    selections
        .iter()
        .map(|s| {
            let axis = s.coordinate.map(|c| match c.text {
                "x" => 1,
                "y" => 2,
                "z" => 3,
                "t" => 4,
                _ => unreachable!("coordinate name checked by parser"),
            });
            if let ExprKind::Range { first, last } = file[s.value].kind {
                let lo = first.map(&mut number).transpose()?;
                let hi = last.map(&mut number).transpose()?;
                Ok(match axis {
                    Some(d) => Selector::Coordinates(d, lo, hi),
                    None => Selector::Points(lo, hi),
                })
            } else {
                let point = number(s.value)?;
                Ok(match axis {
                    Some(d) => Selector::Coordinate(d, point),
                    None => Selector::Point(point),
                })
            }
        })
        .collect()
}

// Names are resolved as objects here, before a folder can be mistaken for
// a scalar or an array. The collection functions require loop execution.
fn object_call(
    store: &Store,
    file: &Parsed<'_>,
    name: Token<'_>,
    args: &[ExprId],
    named: bool,
) -> Result<Value> {
    if name.text != "nameof" {
        return Err(RunError::new(
            "E5011",
            name.start,
            format!("this build cannot run '{}'", name.text),
        ));
    }
    let bad = || RunError::new("E4010", name.start, "nameof needs one folder or array");
    let [mut id] = *args else { return Err(bad()) };
    if named {
        return Err(bad());
    }
    while let ExprKind::Group(inner) = file[id].kind {
        id = inner;
    }
    let ExprKind::Ref(parts) = &file[id].kind else {
        return Err(bad());
    };
    let key = path(parts);
    store
        .resolve(&key)
        .map_err(|_| missing(store, parts, false))?;
    if store.variable(&key).is_ok() {
        return Err(mismatch(file[id].start));
    }
    Ok(Value::Text(parts.last().unwrap().text.into()))
}

enum Work {
    Visit(ExprId),
    Apply {
        id: ExprId,
        base: usize,
        before: usize,
    },
}

fn evaluate(store: &Store, file: &Parsed<'_>, root: ExprId, budget: usize) -> Result<Value> {
    operand(store, file, root, budget)?.value(file[root].start)
}

// Visit children from left to right, then replace their values by one
// result. Flat operator and else-if chains never use the native call stack.
fn operand(
    store: &Store,
    file: &Parsed<'_>,
    mut root: ExprId,
    mut budget: usize,
) -> Result<Evaluated> {
    use Work::{Apply, Visit};
    while let ExprKind::Group(inner) = file[root].kind {
        root = inner;
    }
    let mut work = vec![Visit(root)];
    // The flag records whether the store already accounts for the samples.
    let mut values: Vec<(Value, bool)> = Vec::new();
    while let Some(task) = work.pop() {
        let (at, result) = match task {
            Visit(id) => {
                let expr = &file[id];
                let value = match &expr.kind {
                    ExprKind::Literal(t) => Value::literal(*t),
                    ExprKind::Ref(parts) => match reference(store, parts, budget)? {
                        // The store budget already includes this shared buffer.
                        Value::Array(a) if id == root => return Ok(Evaluated::Reference(a)),
                        array @ Value::Array(_) => {
                            values.push((array, true));
                            continue;
                        }
                        scalar => scalar,
                    },
                    ExprKind::Group(child) => {
                        work.push(Visit(*child));
                        continue;
                    }
                    ExprKind::Call { name, args, named }
                        if matches!(name.text, "nameof" | "folders" | "arrays") =>
                    {
                        object_call(store, file, *name, args, !named.is_empty())?
                    }
                    kind => {
                        work.push(Apply {
                            id,
                            base: values.len(),
                            before: budget,
                        });
                        match kind {
                            ExprKind::Unary { value, .. } => work.push(Visit(*value)),
                            ExprKind::Binary { left, right, .. } => {
                                work.extend([Visit(*right), Visit(*left)])
                            }
                            ExprKind::Conditional {
                                condition,
                                then_value,
                                else_value,
                            } => work.extend([
                                Visit(*else_value),
                                Visit(*then_value),
                                Visit(*condition),
                            ]),
                            ExprKind::Array(ids) => {
                                work.extend(ids.iter().rev().copied().map(Visit))
                            }
                            ExprKind::Call { name, args, named } => {
                                let keys = args
                                    .iter()
                                    .map(|_| None)
                                    .chain(named.iter().map(|a| Some(a.name)));
                                builtin::layout(*name, keys)?;
                                work.extend(named.iter().rev().map(|a| Visit(a.value)));
                                work.extend(args.iter().rev().copied().map(Visit));
                            }
                            ExprKind::Index { base, selections } => {
                                for s in selections.iter().rev() {
                                    work.extend(
                                        bounds(file, s.value)
                                            .into_iter()
                                            .rev()
                                            .flatten()
                                            .map(Visit),
                                    );
                                }
                                work.push(Visit(*base));
                            }
                            _ => unreachable!("command-only form outside an expression"),
                        }
                        continue;
                    }
                };
                (expr.start, value)
            }
            Apply { id, base, before } => {
                let expr = &file[id];
                let at = expr.start;
                // values() drops axes but shares the input buffer. Its result
                // stays borrowed only when its single argument was borrowed.
                let borrowed = matches!(&expr.kind, ExprKind::Call { name, .. } if name.text == "values")
                    && matches!(values.get(base), Some((_, true)));
                let value = {
                    let mut inputs = values.drain(base..).map(|(value, _)| value);
                    let mut next = || inputs.next().expect("each child produces one value");
                    match &expr.kind {
                        ExprKind::Unary { op, .. } => next().unary(*op, budget)?,
                        ExprKind::Binary { op, .. } => next().binary(*op, next(), budget)?,
                        ExprKind::Conditional { .. } => {
                            next().select(at, next(), next(), budget)?
                        }
                        ExprKind::Array(ids) => Value::array(at, file, ids, inputs, budget)?,
                        ExprKind::Call { name, args, named } => {
                            let entries = args
                                .iter()
                                .map(|&id| (None, id))
                                .chain(named.iter().map(|a| (Some(a.name), a.value)));
                            let args = entries
                                .zip(inputs)
                                .map(|((name, id), value)| Argument {
                                    name,
                                    at: file[id].start,
                                    value,
                                })
                                .collect();
                            builtin::call(*name, args, budget)?
                        }
                        ExprKind::Index { selections, .. } => {
                            let object = next();
                            let s = selectors(file, selections, |_| Ok(next()))?;
                            match object.read(at, &s, budget)? {
                                p @ Evaluated::Point(_) if id == root => return Ok(p),
                                other => other.value(at)?,
                            }
                        }
                        _ => unreachable!("only composite expressions need an apply step"),
                    }
                };
                budget = before;
                if borrowed && let Value::Array(a) = value {
                    if id == root {
                        return Ok(Evaluated::Reference(a));
                    }
                    values.push((Value::Array(a), true));
                    continue;
                }
                (at, value)
            }
        };
        budget = budget
            .checked_sub(result.bytes())
            .ok_or_else(|| limit(at))?;
        values.push((result, false));
    }
    Ok(Evaluated::Owned(
        values.pop().expect("an expression has a value").0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use figlab_core::{data::Samples, shaped::Shape};
    use figlab_lang::parser::{FileKind, parse};

    #[test]
    fn references_and_points_need_no_second_sample_buffer() {
        let mut store = Store::default();
        let a = Array::new(Shape::Vector(3), Samples::Int64(vec![1, 2, 3])).unwrap();
        store.insert_array("a", a, OnConflict::Reject).unwrap();
        assert_eq!(store.value_bytes(), 24);

        let expression = |source: &[u8], budget| {
            let file = parse(FileKind::Command, source);
            let StatementKind::Evaluate(id) = file.statements[0].kind else {
                panic!()
            };
            evaluate(&store, &file, id, budget)
        };
        let Value::Array(alias) = expression(b"(a)", 0).unwrap() else {
            panic!()
        };
        let at = Position { line: 1, column: 1 };
        check_definition(&store, "a", &alias, 0, at).unwrap();
        assert_eq!(
            check_definition(&store, "b", &alias, 23, at)
                .unwrap_err()
                .code,
            "E5011"
        );
        check_definition(&store, "b", &alias, 24, at).unwrap();
        assert_eq!(expression(b"sum(values((a)))", 0).unwrap().to_string(), "6");
        assert_eq!(
            expression(b"sum(values(values(a)))", 0)
                .unwrap()
                .to_string(),
            "6"
        );
        let file = parse(FileKind::Command, b"values((a))");
        let StatementKind::Evaluate(id) = file.statements[0].kind else {
            panic!()
        };
        assert!(matches!(
            operand(&store, &file, id, 0),
            Ok(Evaluated::Reference(_))
        ));
        assert!(matches!(
            expression(b"sin(values(zeros(3)))", 47),
            Err(RunError { code: "E5011", .. })
        ));
        assert!(expression(b"sin(values(zeros(3)))", 48).is_ok());
        assert_eq!(expression(b"a[1] + (a)[2]", 0).unwrap().to_string(), "5");
        assert_eq!(expression(b"a[1..1]", 8).unwrap().to_string(), "[2]");
        assert!(matches!(
            expression(b"a[1..1]", 7),
            Err(RunError { code: "E5011", .. })
        ));
    }
}
