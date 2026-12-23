//! Recursive-descent parser for language.md Section 3.
//!
//! The parser does not resolve names or run commands. It reports the first
//! lexical or syntax error in each statement and keeps separate block errors.

mod ast;
mod expr;
mod format;
mod statement;

use crate::lexer::{Diagnostic, Lexed, Position, Token, TokenKind, lex};
pub use ast::*;
pub use format::{format, format_number};

pub(crate) const COMMANDS: &[&str] = include!(concat!(env!("OUT_DIR"), "/commands.rs"));

// Keep recursive expression parsing and the recursive statement tree safe
// on native and wasm stacks. Each has its own counter.
const MAX_DEPTH: usize = 128;

/// The grammar for the source file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileKind {
    /// Commands, scripts and history (.figc).
    Command,
    /// Function definitions (.figf).
    Function,
}

// Retain the enclosing statements while parsing a body. A broken header still
// opens a block. Keep checking its body but do not promote it to top level.
struct Block<'a> {
    indent: usize,
    header: Option<Statement<'a>>,
    outer: Vec<Statement<'a>>,
}

impl<'a> Block<'a> {
    fn close(self, statements: &mut Vec<Statement<'a>>, end: Option<usize>) {
        let inner = std::mem::replace(statements, self.outer);
        if let Some(line) = end
            && let Some(mut header) = self.header
            && let StatementKind::For { body, end_line, .. } = &mut header.kind
        {
            *body = inner;
            *end_line = line;
            statements.push(header);
        }
    }
}

/// Parse source bytes, retaining valid statements and all diagnostics.
pub fn parse(kind: FileKind, source: &[u8]) -> Parsed<'_> {
    parse_lines(kind, &mut lex(source))
}

// The formatter also uses the tokens, including punctuation outside the tree.
pub(crate) fn parse_lines<'a>(kind: FileKind, lexed: &mut Lexed<'a>) -> Parsed<'a> {
    parse_lines_at(kind, lexed, None).0
}

// For an editor cursor, keep any open loop at EOF separate from the strict tree.
pub(crate) fn parse_lines_at<'a>(
    kind: FileKind,
    lexed: &mut Lexed<'a>,
    cursor: Option<usize>,
) -> (Parsed<'a>, Option<Statement<'a>>) {
    let mut result = Parsed {
        errors: std::mem::take(&mut lexed.layout_errors),
        ..Parsed::default()
    };
    let mut blocks: Vec<Block> = Vec::new();
    let mut statements = Vec::new();
    for line in &mut lexed.lines {
        let Some(first) = line.tokens.first() else {
            result.errors.extend(line.error);
            continue;
        };
        let mut parser = Parser {
            tokens: &line.tokens,
            end: line.tokens.last().unwrap().end(),
            lexical: line.error,
            expressions: &mut result.expressions,
            depth: 0,
        };
        let closes = first.text == "end";
        let syntax = if closes {
            parser.eat("end");
            parser.finish().map(|_| None)
        } else if kind == FileKind::Command && first.text == "for" && blocks.len() >= MAX_DEPTH {
            // Dropping and formatting the tree both recurse through loop bodies.
            // Count headers even when indentation is wrong. A rejected header
            // still opens a block for recovery, without adding a tree node.
            Err(parser.error("E2001"))
        } else {
            parser
                .statement(kind, std::mem::take(&mut line.documentation))
                .and_then(|statement| {
                    parser.finish()?;
                    Ok(Some(Statement {
                        start: first.start,
                        kind: statement,
                    }))
                })
        };
        let statement = match (line.error, syntax) {
            (None, Ok(statement)) => statement,
            (lexical, syntax) => {
                result
                    .errors
                    .extend(lexical.into_iter().chain(syntax.err()).min_by_key(|e| e.at));
                None
            }
        };

        if first.text == "for" {
            blocks.push(Block {
                indent: line.indent,
                header: statement,
                outer: std::mem::take(&mut statements),
            });
        } else if closes {
            if let Some(index) = blocks.iter().rposition(|block| block.indent == line.indent) {
                for block in blocks.drain(index..).rev() {
                    let end = (block.indent == line.indent).then_some(first.start.line);
                    block.close(&mut statements, end);
                }
            }
        } else {
            statements.extend(statement);
        }
    }
    let mut unfinished = None;
    if let Some(outer) = blocks.first_mut() {
        result.statements = std::mem::take(&mut outer.outer);
        if let Some(line) = cursor
            && outer.header.as_ref().is_some_and(|h| h.start.line < line)
        {
            // Close from the inside out beyond the cursor. Keep E1010 and
            // leave the public statement list exactly as the parser saw it.
            for block in blocks.into_iter().rev() {
                block.close(&mut statements, Some(usize::MAX));
            }
            unfinished = statements.pop();
        }
    } else {
        result.statements = statements;
    }
    result.errors.sort_by_key(|error| error.at);
    (result, unfinished)
}

type Result<T> = std::result::Result<T, Diagnostic>;

struct Parser<'t, 'a> {
    tokens: &'t [Token<'a>],
    end: Position,
    lexical: Option<Diagnostic>,
    expressions: &'t mut Vec<Expr<'a>>,
    depth: usize,
}

impl<'a> Parser<'_, 'a> {
    fn peek(&self) -> &'a str {
        self.tokens.first().map_or("", |t| t.text)
    }

    fn kind(&self) -> Option<TokenKind> {
        self.tokens.first().map(|t| t.kind)
    }

    fn at(&self) -> Position {
        self.tokens.first().map_or(self.end, |t| t.start)
    }

    fn error(&self, code: &'static str) -> Diagnostic {
        // Invalid bytes can interrupt a token or truncate the line. In either
        // case a syntax error at this point would obscure the lexical error.
        if matches!(self.kind(), Some(TokenKind::Invalid) | None)
            && let Some(error) = self.lexical
        {
            return error;
        }
        Diagnostic {
            code,
            at: self.at(),
        }
    }

    fn unexpected(&self) -> Diagnostic {
        if matches!(self.kind(), Some(TokenKind::Length | TokenKind::Color)) {
            self.error("E2013")
        } else {
            self.error("E2001")
        }
    }

    fn take(&mut self) -> Result<Token<'a>> {
        let (token, rest) = self.tokens.split_first().ok_or_else(|| self.unexpected())?;
        self.tokens = rest;
        Ok(*token)
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.peek() != text {
            return false;
        }
        self.tokens = &self.tokens[1..];
        true
    }

    fn expect(&mut self, text: &str) -> Result<()> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    fn finish(&self) -> Result<()> {
        if self.tokens.is_empty() {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    fn name(&mut self) -> Result<Token<'a>> {
        if self.kind() == Some(TokenKind::Word) {
            self.take()
        } else {
            Err(self.unexpected())
        }
    }

    // A command name is special only in statement position (language.md 3.1).
    fn reference(&mut self) -> Result<Vec<Token<'a>>> {
        let mut path = vec![self.name()?];
        while self.eat(".") {
            path.push(self.name()?);
        }
        Ok(path)
    }

    fn named(&self, offset: usize) -> bool {
        self.tokens
            .get(offset)
            .is_some_and(|t| t.kind == TokenKind::Word)
            && self.tokens.get(offset + 1).is_some_and(|t| t.text == "=")
    }

    fn add(&mut self, start: Position, kind: ExprKind<'a>) -> ExprId {
        let id = ExprId(self.expressions.len());
        self.expressions.push(Expr { start, kind });
        id
    }

    // Flat operator and else-if chains use explicit stacks.
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == MAX_DEPTH {
            return Err(self.error("E2001"));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }
}
