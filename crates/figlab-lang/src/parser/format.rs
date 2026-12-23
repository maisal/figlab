//! Canonical source layout (language.md 10.3).

use super::{ExprKind, FileKind, NamedValue, Parsed, Statement, StatementKind, parse_lines};
use crate::checker;
use crate::lexer::{Diagnostic, LogicalLine, Position, Token, TokenKind, lex};
use std::collections::{BTreeMap, BTreeSet};

/// Format a script or procedure file without running it or resolving names.
/// Return all parser diagnostics instead of rewriting a partial syntax tree.
pub fn format(kind: FileKind, source: &[u8]) -> Result<String, Vec<Diagnostic>> {
    let mut lexed = lex(source);
    let tree = parse_lines(kind, &mut lexed);
    if !tree.errors.is_empty() {
        return Err(tree.errors);
    }

    // The lexer checked every byte, including those in comments.
    let text = str::from_utf8(source).expect("valid after lexing");
    let physical: Vec<_> = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .collect();
    let layout = Layout::new(&tree);
    let mut output = String::new();
    let mut consumed = 0;
    for line in lexed.lines {
        let first = line.tokens[0].start.line;
        // Keep blank and comment-only lines, including the exact sequence
        // immediately before a function definition.
        copy_lines(&mut output, &physical[consumed..first - 1]);
        layout.statement(&mut output, &line, &physical);
        consumed = line.tokens.last().unwrap().start.line;
    }
    copy_lines(&mut output, &physical[consumed..]);
    Ok(output)
}

fn copy_lines(output: &mut String, lines: &[&str]) {
    for line in lines {
        if !line.trim_start_matches(' ').is_empty() {
            output.push_str(line);
        }
        output.push('\n');
    }
}

// Preserve parentheses, punctuation, comments and the spelling of strings.
// Use the tree where neighboring tokens alone do not tell us how to join them.
#[derive(Default)]
struct Layout<'a> {
    tight_after: BTreeSet<Position>,
    arrays: BTreeSet<Position>,
    parents: BTreeSet<Position>,
    options: BTreeMap<usize, &'a [NamedValue<'a>]>,
}

impl<'a> Layout<'a> {
    fn new(tree: &'a Parsed<'a>) -> Self {
        let mut layout = Self::default();
        // Walk the flat arena. A long operator chain never needs recursion.
        for expr in &tree.expressions {
            match &expr.kind {
                ExprKind::Unary { op, .. } if op.text == "-" => {
                    layout.tight_after.insert(op.start);
                }
                ExprKind::Call { name, .. } => {
                    layout.tight_after.insert(name.start);
                }
                ExprKind::Array(_) => {
                    layout.arrays.insert(expr.start);
                }
                ExprKind::Parent => {
                    layout.parents.insert(expr.start);
                }
                _ => {}
            }
        }
        layout.statements(&tree.statements);
        layout
    }

    fn statements(&mut self, statements: &'a [Statement<'a>]) {
        for statement in statements {
            match &statement.kind {
                StatementKind::Function { name, .. } => {
                    self.tight_after.insert(name.start);
                }
                StatementKind::Command { options, .. } if !options.is_empty() => {
                    self.options.insert(statement.start.line, options);
                }
                StatementKind::For { body, .. } => self.statements(body),
                _ => {}
            }
        }
    }

    fn statement(&self, out: &mut String, line: &LogicalLine<'_>, physical: &[&str]) {
        let tokens = &line.tokens;
        let start = tokens[0];
        let continuation = " ".repeat(line.indent + 4);
        let indent = &continuation[..line.indent];
        out.push_str(indent);

        // Only top-level command options move. Named arguments, fields of
        // records and coordinate selections retain their original order.
        let options = self
            .options
            .get(&start.start.line)
            .copied()
            .unwrap_or_default();
        let command = checker::lookup(start.text);
        let order = |key: &str| command.and_then(|cmd| cmd.option_index(key));
        let mut parts = Vec::with_capacity(options.len() + 1);
        let mut offset = 0;
        for end in options
            .iter()
            .map(|o| tokens.partition_point(|t| t.start < o.name.start))
            .chain([tokens.len()])
        {
            let part = self.part(tokens, offset..end, physical, &continuation);
            parts.push((tokens[offset].text, part));
            offset = end;
        }
        let ((_, head), tail) = parts.split_first_mut().unwrap();
        // Keep source order for unknown keys and relative order for duplicates.
        if tail.iter().all(|(key, _)| order(key).is_some()) {
            tail.sort_by_key(|(key, _)| order(key));
        }
        let length = line.indent
            + head.text.chars().count()
            + tail
                .iter()
                .map(|(_, p)| 1 + p.text.chars().count())
                .sum::<usize>();
        let wrap = length > 100
            || head.trailing_comment
            || head.text.contains('\n')
            || tail.iter().any(|(_, p)| p.text.contains('\n'))
            || tail.iter().rev().skip(1).any(|(_, p)| p.trailing_comment);
        out.push_str(&head.text);
        for (key, part) in tail {
            // A line starting with 'end' would close a loop. The parser
            // allows unknown names here for a later command check.
            if wrap && *key != "end" {
                out.push('\n');
                out.push_str(&continuation);
            } else {
                out.push(' ');
            }
            out.push_str(&part.text);
        }
        out.push('\n');
    }

    // Render the head or one option. Attach an inline comment to the
    // preceding token and intervening comment-only lines to the next one.
    fn part(
        &self,
        tokens: &[Token<'_>],
        range: std::ops::Range<usize>,
        physical: &[&str],
        continuation: &str,
    ) -> Part {
        let mut part = Part::default();
        let mut depth = 0;
        let offset = range.start;
        for i in range {
            let token = tokens[i];
            if i > 0 {
                let prev = tokens[i - 1];
                if prev.start.line + 1 < token.start.line {
                    for comment in &physical[prev.start.line..token.start.line - 1] {
                        if !part.text.is_empty() {
                            part.new_line(continuation);
                        }
                        part.text.push_str(comment.trim_start_matches(' '));
                        part.trailing_comment = true;
                    }
                }
                if part.trailing_comment {
                    part.new_line(continuation);
                } else if i > offset && self.space(prev, token, depth != 0 || offset != 0) {
                    part.text.push(' ');
                }
            }
            write_token(&mut part.text, token);
            match token.text {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                _ => {}
            }
            if tokens
                .get(i + 1)
                .is_none_or(|next| next.start.line != token.start.line)
            {
                part.inline_comment(token, physical[token.start.line - 1]);
            }
        }
        part
    }

    fn space(&self, left: Token<'_>, right: Token<'_>, named: bool) -> bool {
        match (left.text, right.text) {
            ("(", _) | ("[", _) | (_, ")" | "]" | ",") => false,
            (",", _) => true,
            ("=", _) | (_, "=") => !named,
            ("..", _) => self.parents.contains(&left.start),
            (_, "..") => self.parents.contains(&right.start),
            ("." | "^", _) | (_, "." | "^") => false,
            _ if self.tight_after.contains(&left.start) => false,
            (_, "[") => self.arrays.contains(&right.start),
            _ => true,
        }
    }
}

#[derive(Default)]
struct Part {
    text: String,
    trailing_comment: bool,
}

impl Part {
    fn inline_comment(&mut self, token: Token<'_>, line: &str) {
        if let Some((at, _)) = line.char_indices().nth(token.end().column - 1) {
            let comment = line[at..].trim_start_matches(' ');
            if !comment.is_empty() {
                self.text.push(' ');
                self.text.push_str(comment);
                self.trailing_comment = true;
            }
        }
    }

    fn new_line(&mut self, indent: &str) {
        self.text.push('\n');
        self.text.push_str(indent);
        self.trailing_comment = false;
    }
}

fn write_token(out: &mut String, token: Token<'_>) {
    let (number, unit) = match token.kind {
        TokenKind::Number => (token.text, ""),
        TokenKind::Length => token.text.split_at(token.text.len() - 2),
        _ => return out.push_str(token.text),
    };
    let value: f64 = number.parse().expect("checked number");
    out.push_str(&format_number(value));
    out.push_str(unit);
}

/// Canonical numeric text for both source formatting and `str()`.
pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return value.to_string();
    }
    let decimal = value.to_string();
    let scientific = format!("{value:e}");
    // Moving the decimal point past the last digit can shorten the exponent
    // form further. All three use Rust's round-tripping significant digits.
    let (mantissa, exponent) = scientific.split_once('e').unwrap();
    let digits = mantissa.replace('.', "");
    let power =
        exponent.parse::<i32>().unwrap() - (digits.trim_start_matches('-').len() as i32 - 1);
    let integer = format!("{digits}e{power}");
    [decimal, scientific, integer]
        .into_iter()
        .min_by_key(String::len)
        .unwrap()
}
