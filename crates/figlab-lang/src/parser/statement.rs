use super::*;

impl<'a> Parser<'_, 'a> {
    pub(super) fn statement(
        &mut self,
        file: FileKind,
        documentation: Vec<(Position, &'a str)>,
    ) -> Result<StatementKind<'a>> {
        if file == FileKind::Function {
            if !self.eat("fn") {
                return Err(self.error("E2010"));
            }
            let name = self.name()?;
            self.expect("(")?;
            let inputs = self.names()?;
            let parameters = if self.eat("|") {
                self.names()?
            } else {
                Vec::new()
            };
            self.expect(")")?;
            self.expect("=")?;
            return Ok(StatementKind::Function {
                name,
                inputs,
                parameters,
                body: self.expr()?,
                documentation,
            });
        }
        match self.peek() {
            "fn" => Err(self.error("E2009")),
            "let" | "array" => {
                let keyword = self.take()?;
                let target = self.reference()?;
                self.expect("=")?;
                Ok(StatementKind::Define {
                    keyword,
                    target,
                    value: self.expr()?,
                })
            }
            "for" => {
                self.take()?;
                let variable = self.name()?;
                self.expect("in")?;
                let iterable = self.range_or_expr(true)?;
                self.expect("do")?;
                if !self.tokens.is_empty() {
                    return Err(self.error("E2012"));
                }
                Ok(StatementKind::For {
                    variable,
                    iterable,
                    body: Vec::new(),
                    // parse_lines fills in the body and its closing line together.
                    end_line: self.end.line,
                })
            }
            name if COMMANDS.contains(&name) => self.command(),
            _ => self.assign_or_expr(),
        }
    }

    fn names(&mut self) -> Result<Vec<Token<'a>>> {
        let mut names = vec![self.name()?];
        while self.eat(",") {
            names.push(self.name()?);
        }
        Ok(names)
    }

    fn assign_or_expr(&mut self) -> Result<StatementKind<'a>> {
        let target = self.expr()?;
        if !matches!(self.peek(), "=" | "+=" | "-=" | "*=" | "/=") {
            return Ok(StatementKind::Evaluate(target));
        }
        let Expr { start, kind } = &self.expressions[target.0];
        let at = *start;
        match kind {
            ExprKind::Ref(_) => {}
            ExprKind::Index { base, selections }
                if matches!(self.expressions[base.0].kind, ExprKind::Ref(_)) =>
            {
                if selections.iter().any(|s| {
                    s.coordinate.is_some()
                        && !matches!(self.expressions[s.value.0].kind, ExprKind::Range { .. })
                }) {
                    return Err(Diagnostic { code: "E2003", at });
                }
            }
            _ => return Err(Diagnostic { code: "E2002", at }),
        }
        Ok(StatementKind::Assign {
            target,
            op: self.take()?,
            value: self.expr()?,
        })
    }

    fn command(&mut self) -> Result<StatementKind<'a>> {
        let name = self.take()?;
        let mut args = Vec::new();
        let mut options = Vec::new();
        while !self.tokens.is_empty() {
            if self.named(0) {
                options.push(self.option()?);
            } else if !options.is_empty() {
                if matches!(
                    self.kind(),
                    Some(TokenKind::String | TokenKind::Number | TokenKind::Word)
                ) || matches!(self.peek(), "-" | "(" | "..")
                {
                    return Err(self.error("E2007"));
                }
                return Err(self.unexpected());
            } else {
                args.push(self.argument()?);
            }
        }
        Ok(StatementKind::Command {
            name,
            args,
            options,
        })
    }

    fn argument(&mut self) -> Result<Argument<'a>> {
        let start = self.at();
        let mut vs = None;
        let value = match self.peek() {
            ".." => {
                self.take()?;
                self.add(start, ExprKind::Parent)
            }
            "(" => self.group()?,
            "-" => {
                let op = self.take()?;
                if self.kind() != Some(TokenKind::Number) {
                    return Err(self.unexpected());
                }
                let value = self.literal()?;
                self.add(start, ExprKind::Unary { op, value })
            }
            _ if matches!(self.kind(), Some(TokenKind::Number | TokenKind::String)) => {
                self.literal()?
            }
            _ => {
                if self.peek() == "vs" {
                    vs = Some(self.take()?);
                }
                let at = self.at();
                let path = self.reference()?;
                let base = self.add(at, ExprKind::Ref(path));
                self.index(base)?
            }
        };
        Ok(Argument { vs, value })
    }

    fn option(&mut self) -> Result<NamedValue<'a>> {
        let name = self.name()?;
        self.expect("=")?;
        let value = self.option_value()?;
        Ok(NamedValue { name, value })
    }

    fn option_value(&mut self) -> Result<ExprId> {
        let start = self.at();
        if self.named(0) {
            return Err(self.unexpected());
        }
        if matches!(self.kind(), Some(TokenKind::Length | TokenKind::Color)) {
            return self.literal();
        }
        if self.peek() == "(" && self.named(1) {
            self.take()?;
            return self.nested(|parser| {
                let mut fields = vec![parser.option()?];
                while parser.eat(",") {
                    fields.push(parser.option()?);
                }
                parser.expect(")")?;
                Ok(parser.add(start, ExprKind::Record(fields)))
            });
        }
        if self.eat("[") {
            return self.nested(|parser| {
                let mut items = Vec::new();
                if !parser.eat("]") {
                    items.push(parser.option_value()?);
                    while parser.eat(",") {
                        items.push(parser.option_value()?);
                    }
                    parser.expect("]")?;
                }
                Ok(parser.add(start, ExprKind::List(items)))
            });
        }
        self.range_or_expr(false)
    }
}
