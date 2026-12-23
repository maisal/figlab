//! Keep the original storage type for references. Only a numeric operation
//! materializes binary64 samples. Array operators share figlab-core's rules.

use super::*;
use figlab_core::{
    data::Samples,
    shaped::{Binary, Shape, Unary},
};
use figlab_lang::lexer::TokenKind;

impl From<shaped::Value> for Value {
    fn from(value: shaped::Value) -> Self {
        match value {
            shaped::Value::Scalar(n) => Self::Number(n),
            shaped::Value::Array(a) => Self::Array(Array::from_expression(a, String::new())),
        }
    }
}

impl Value {
    pub(super) fn bytes(&self) -> usize {
        match self {
            Self::Number(_) => 0,
            Self::Text(s) => s.capacity(),
            Self::Array(a) => a.bytes().saturating_add(a.unit().len()),
        }
    }

    pub(super) fn literal(token: Token<'_>) -> Self {
        let s = token.text;
        if token.kind == TokenKind::String {
            return Self::Text(s[1..s.len() - 1].replace("\"\"", "\""));
        }
        Self::Number(match s {
            "true" => 1.0,
            "false" => 0.0,
            "pi" => std::f64::consts::PI,
            "nan" => f64::NAN,
            "inf" => f64::INFINITY,
            _ => s.parse().expect("lexer validated number"),
        })
    }

    pub(super) fn array(
        at: Position,
        file: &Parsed<'_>,
        ids: &[ExprId],
        values: impl Iterator<Item = Self>,
        budget: usize,
    ) -> Result<Self> {
        let n = ids.len();
        let shape = Shape::Vector(n);
        let mut values = values.peekable();
        let samples = if matches!(values.peek(), Some(Self::Text(_))) {
            let mut text = Vec::new();
            // Charge each string slot at the native width on wasm too.
            if n > budget / 24 || text.try_reserve_exact(n).is_err() {
                return Err(limit(at));
            }
            for (id, value) in ids.iter().zip(values) {
                let Self::Text(s) = value else {
                    return Err(mismatch(file[*id].start));
                };
                text.push(Some(s));
            }
            Samples::Text(text)
        } else {
            let mut numbers = Vec::new();
            if n > budget / size_of::<f64>() || numbers.try_reserve_exact(n).is_err() {
                return Err(limit(at));
            }
            for (id, value) in ids.iter().zip(values) {
                let Self::Number(x) = value else {
                    return Err(mismatch(file[*id].start));
                };
                numbers.push(x);
            }
            Samples::Float64(numbers)
        };
        Array::new(shape, samples)
            .map(Self::Array)
            .map_err(|e| failure(at, e))
    }

    pub(super) fn numbers(&self, at: Position, budget: &mut usize) -> Result<shaped::Value> {
        match self {
            Self::Number(n) => Ok(shaped::Value::Scalar(*n)),
            Self::Array(a) => {
                let numbers = a.to_numbers(*budget).map_err(|e| failure(at, e))?;
                let bytes = numbers
                    .coordinates()
                    .iter()
                    .flatten()
                    .fold(std::mem::size_of_val(numbers.values()), |n, axis| {
                        n.saturating_add(axis.unit.len())
                    });
                *budget = budget.checked_sub(bytes).ok_or_else(|| limit(at))?;
                Ok(shaped::Value::Array(numbers))
            }
            Self::Text(_) => Err(mismatch(at)),
        }
    }

    pub(super) fn unary(self, op: Token<'_>, mut budget: usize) -> Result<Self> {
        let action = if op.text == "-" {
            Unary::Negate
        } else {
            Unary::Not
        };
        self.numbers(op.start, &mut budget)?
            .unary(action, budget)
            .map(Self::from)
            .map_err(|e| failure(op.start, e))
    }

    fn is_text(&self) -> bool {
        matches!(self, Self::Text(_))
            || matches!(self, Self::Array(a) if matches!(a.samples(), Samples::Text(_)))
    }

    fn text(self, at: Position) -> Result<TextValue> {
        match self {
            Self::Text(s) => Ok(TextValue::Scalar(s)),
            Self::Array(a) if matches!(a.samples(), Samples::Text(_)) => Ok(TextValue::Array(a)),
            _ => Err(mismatch(at)),
        }
    }

    pub(super) fn binary(mut self, op: Token<'_>, right: Self, mut budget: usize) -> Result<Self> {
        if let (Self::Text(a), Self::Text(b)) = (&mut self, &right) {
            return Ok(Self::Number(f64::from(match op.text {
                "+" | "+=" => {
                    if b.len() > budget || a.try_reserve_exact(b.len()).is_err() {
                        return Err(limit(op.start));
                    }
                    a.push_str(b);
                    return Ok(self);
                }
                "==" => *a == *b,
                "!=" => *a != *b,
                "<" => *a < *b,
                "<=" => *a <= *b,
                ">" => *a > *b,
                ">=" => *a >= *b,
                _ => return Err(mismatch(op.start)),
            })));
        }
        let action = match op.text {
            "+" | "+=" => Binary::Add,
            "-" | "-=" => Binary::Subtract,
            "*" | "*=" => Binary::Multiply,
            "/" | "/=" => Binary::Divide,
            "^" => Binary::Power,
            "==" => Binary::Equal,
            "!=" => Binary::NotEqual,
            "<" => Binary::Less,
            "<=" => Binary::LessEqual,
            ">" => Binary::Greater,
            ">=" => Binary::GreaterEqual,
            "and" => Binary::And,
            "or" => Binary::Or,
            _ => unreachable!("parser validated binary operator"),
        };
        if self.is_text() || right.is_text() {
            return self
                .text(op.start)?
                .binary_array(action, &right.text(op.start)?, budget)
                .map(Self::Array)
                .map_err(|e| failure(op.start, e));
        }
        let lhs = self.numbers(op.start, &mut budget)?;
        let rhs = right.numbers(op.start, &mut budget)?;
        lhs.binary(action, &rhs, budget)
            .map(Self::from)
            .map_err(|e| failure(op.start, e))
    }

    pub(super) fn select(
        self,
        at: Position,
        yes: Self,
        no: Self,
        mut budget: usize,
    ) -> Result<Self> {
        if let (Self::Number(n), Self::Text(_), Self::Text(_)) = (&self, &yes, &no) {
            return Ok(if *n != 0.0 { yes } else { no });
        }
        let condition = self.numbers(at, &mut budget)?;
        if yes.is_text() || no.is_text() {
            return TextValue::select_array(&condition, &yes.text(at)?, &no.text(at)?, budget)
                .map(Self::Array)
                .map_err(|e| failure(at, e));
        }
        let a = yes.numbers(at, &mut budget)?;
        let b = no.numbers(at, &mut budget)?;
        condition
            .select(&a, &b, budget)
            .map(Self::from)
            .map_err(|e| failure(at, e))
    }

    pub(super) fn read(
        self,
        at: Position,
        selectors: &[Selector],
        mut budget: usize,
    ) -> Result<Evaluated> {
        let Self::Array(original) = &self else {
            return Err(mismatch(at));
        };
        if matches!(original.samples(), Samples::Text(_)) {
            return match original
                .read_text(selectors, budget)
                .map_err(|e| failure(at, e))?
            {
                TextValue::Scalar(text) => Ok(Evaluated::Owned(Self::Text(text))),
                TextValue::Array(array) => Ok(Evaluated::Owned(Self::Array(array))),
            };
        }
        match original
            .read_stored(selectors, budget)
            .map_err(|e| failure(at, e))?
        {
            Some(Stored::Point(p)) => return Ok(Evaluated::Point(p)),
            Some(Stored::Array(a)) => return Ok(Evaluated::Owned(Self::Array(a))),
            None => {}
        }
        let shaped::Value::Array(a) = self.numbers(at, &mut budget)? else {
            unreachable!("only arrays can be indexed")
        };
        let result = a.read(selectors, budget).map_err(|e| failure(at, e))?;
        Ok(Evaluated::Owned(match result {
            shaped::Value::Array(array) => {
                Self::Array(Array::from_expression(array, original.unit().to_owned()))
            }
            scalar => scalar.into(),
        }))
    }
}
