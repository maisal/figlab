use super::*;

// Higher numbers bind more tightly. A prefix operator has no left operand.
const LOGIC: u8 = 1;
const NOT: u8 = 2;
const COMPARISON: u8 = 3;
const NEGATION: u8 = 6;
const POWER: u8 = 7;

fn precedence(text: &str) -> Option<u8> {
    match text {
        "and" | "or" => Some(LOGIC),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => Some(COMPARISON),
        "+" | "-" => Some(4),
        "*" | "/" => Some(5),
        "^" => Some(POWER),
        _ => None,
    }
}

struct Pending<'a> {
    op: Token<'a>,
    left: Option<ExprId>,
    precedence: u8,
}

impl<'a> Parser<'_, 'a> {
    pub(super) fn expr(&mut self) -> Result<ExprId> {
        self.nested(|parser| {
            if parser.peek() == "if" {
                parser.conditional()
            } else {
                parser.operators()
            }
        })
    }

    // A flat chain has one pending conditional per branch. Build the tree
    // from the final else back to the first if, without nesting the parser.
    fn conditional(&mut self) -> Result<ExprId> {
        let mut branches = Vec::new();
        while self.peek() == "if" {
            let start = self.take()?.start;
            let condition = self.expr()?;
            self.expect("then")?;
            let then_value = self.expr()?;
            self.expect("else")?;
            branches.push((start, condition, then_value));
        }
        let mut value = self.operators()?;
        for (start, condition, then_value) in branches.into_iter().rev() {
            value = self.add(
                start,
                ExprKind::Conditional {
                    condition,
                    then_value,
                    else_value: value,
                },
            );
        }
        Ok(value)
    }

    // Fold operators before a weaker one. At equal precedence, fold before
    // the next operator for left associativity and defer powers to the right.
    fn operators(&mut self) -> Result<ExprId> {
        let mut pending: Vec<Pending> = Vec::new();
        let mut logic = None;
        let mut compared = false;
        loop {
            while matches!(self.peek(), "-" | "not") {
                let precedence = if self.peek() == "-" { NEGATION } else { NOT };
                if precedence == NOT && pending.last().is_some_and(|op| op.precedence > NOT) {
                    return Err(self.unexpected());
                }
                pending.push(Pending {
                    left: None,
                    op: self.take()?,
                    precedence,
                });
            }
            let primary = self.primary()?;
            let mut value = self.index(primary)?;
            let level = precedence(self.peek()).unwrap_or(0);
            if level == LOGIC {
                if logic.is_some_and(|op| op != self.peek()) {
                    return Err(self.error("E2004"));
                }
                logic = Some(self.peek());
                compared = false;
            } else if level == COMPARISON {
                if compared {
                    return Err(self.error("E2005"));
                }
                compared = true;
            }
            while pending
                .last()
                .is_some_and(|p| p.precedence > level || (p.precedence == level && level != POWER))
            {
                let Pending { op, left, .. } = pending.pop().unwrap();
                value = if let Some(left) = left {
                    self.add(
                        self.expressions[left.0].start,
                        ExprKind::Binary {
                            left,
                            op,
                            right: value,
                        },
                    )
                } else {
                    self.add(op.start, ExprKind::Unary { op, value })
                };
            }
            if level == 0 {
                return Ok(value);
            }
            pending.push(Pending {
                left: Some(value),
                op: self.take()?,
                precedence: level,
            });
        }
    }

    fn primary(&mut self) -> Result<ExprId> {
        let start = self.at();
        match self.peek() {
            "if" => Err(self.error("E2006")),
            "then" | "else" | "and" | "or" | "vs" | "do" | "end" | "in" | "fn" | "for" | "let"
            | "array" => Err(self.unexpected()),
            "true" | "false" | "nan" | "inf" | "pi" => self.literal(),
            "(" => self.group(),
            "[" => {
                self.take()?;
                let mut values = vec![self.expr()?];
                while self.eat(",") {
                    values.push(self.expr()?);
                }
                self.expect("]")?;
                Ok(self.add(start, ExprKind::Array(values)))
            }
            _ if matches!(self.kind(), Some(TokenKind::Number | TokenKind::String)) => {
                self.literal()
            }
            word if word != "root" && self.tokens.get(1).is_some_and(|t| t.text == "(") => {
                self.call()
            }
            _ => {
                let path = self.reference()?;
                Ok(self.add(start, ExprKind::Ref(path)))
            }
        }
    }

    pub(super) fn group(&mut self) -> Result<ExprId> {
        let start = self.at();
        self.expect("(")?;
        let value = self.expr()?;
        self.expect(")")?;
        Ok(self.add(start, ExprKind::Group(value)))
    }

    pub(super) fn literal(&mut self) -> Result<ExprId> {
        let token = self.take()?;
        Ok(self.add(token.start, ExprKind::Literal(token)))
    }

    fn call(&mut self) -> Result<ExprId> {
        let name = self.name()?;
        self.expect("(")?;
        let mut args = Vec::new();
        let mut named = Vec::new();
        if !self.eat(")") {
            loop {
                if self.named(0) {
                    let name = self.name()?;
                    self.expect("=")?;
                    named.push(NamedValue {
                        name,
                        value: self.expr()?,
                    });
                } else if !named.is_empty() {
                    if matches!(
                        self.kind(),
                        Some(TokenKind::String | TokenKind::Number | TokenKind::Word)
                    ) || matches!(self.peek(), "-" | "(" | "[")
                    {
                        return Err(self.error("E2008"));
                    }
                    return Err(self.unexpected());
                } else {
                    args.push(self.expr()?);
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        Ok(self.add(name.start, ExprKind::Call { name, args, named }))
    }

    pub(super) fn index(&mut self, base: ExprId) -> Result<ExprId> {
        if !self.eat("[") {
            return Ok(base);
        }
        let mut selections = Vec::new();
        loop {
            let coordinate = if matches!(self.peek(), "x" | "y" | "z" | "t") && self.named(0) {
                let token = self.take()?;
                self.expect("=")?;
                Some(token)
            } else {
                None
            };
            selections.push(Selection {
                coordinate,
                value: self.range_or_expr(false)?,
            });
            if !self.eat(",") {
                break;
            }
        }
        self.expect("]")?;
        Ok(self.add(
            self.expressions[base.0].start,
            ExprKind::Index { base, selections },
        ))
    }

    pub(super) fn range_or_expr(&mut self, in_loop: bool) -> Result<ExprId> {
        let start = self.at();
        let mut first = None;
        if self.peek() != ".." {
            let value = self.expr()?;
            if self.peek() != ".." {
                return Ok(value);
            }
            first = Some(value);
        }
        let dots = self.take()?;
        // A following option starts a new value, even if the range is open.
        let open = matches!(self.peek(), "" | "," | ")" | "]" | "do") || self.named(0);
        if in_loop && (first.is_none() || open) {
            return Err(Diagnostic {
                code: "E2011",
                at: dots.start,
            });
        }
        let last = if open { None } else { Some(self.expr()?) };
        Ok(self.add(start, ExprKind::Range { first, last }))
    }
}
