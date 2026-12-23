//! Editor analysis of a complete document, including incomplete statements.

use crate::{
    checker::{
        CommandError,
        semantic::{self, Project},
    },
    functions,
    lexer::{Position, TokenKind, lex_with_comments},
    parser::{COMMANDS, FileKind, Parsed, parse_lines},
};

/// A physical span. The start and exclusive end count Unicode code points.
#[derive(Debug)]
pub struct Span<'a> {
    /// Lexical role for highlighting and completion.
    pub role: &'static str,
    /// The original spelling, without leading or trailing whitespace.
    pub text: &'a str,
    /// Physical position of the first character.
    pub start: Position,
    /// Column just after the span.
    pub end: usize,
    /// First physical line of the logical statement. Zero for comments.
    pub statement: usize,
}

/// Lex once and retain spans even for statements the parser cannot recover.
pub fn analyze(kind: FileKind, source: &str) -> (Vec<Span<'_>>, Vec<CommandError>) {
    analyze_with_project(kind, source, None)
}

/// Analyze a document against an optional snapshot, without reading sample data.
pub fn analyze_with_project<'a>(
    kind: FileKind,
    source: &'a str,
    project: Option<&Project>,
) -> (Vec<Span<'a>>, Vec<CommandError>) {
    let mut spans = Vec::new();
    let mut lines = lex_with_comments(source.as_bytes(), |start, text| {
        spans.push(Span {
            role: "comment",
            text,
            start,
            end: start.column + text.chars().count(),
            statement: 0,
        });
    });
    for line in &lines.lines {
        let Some(first) = line.tokens.first() else {
            continue;
        };
        let command = COMMANDS.contains(&first.text);
        let mut depth = 0usize;
        for (index, token) in line.tokens.iter().enumerate() {
            let role = match token.kind {
                TokenKind::Word if index == 0 && command => "command",
                TokenKind::Word
                    if command
                        && depth == 0
                        && line.tokens.get(index + 1).is_some_and(|t| t.text == "=") =>
                {
                    "option"
                }
                TokenKind::Word if figlab_core::names::is_reserved(token.text) => "keyword",
                TokenKind::Word => "name",
                TokenKind::Length => "length",
                TokenKind::Color => "color",
                TokenKind::Number => "number",
                TokenKind::String => "string",
                TokenKind::Symbol => "symbol",
                TokenKind::Invalid => "invalid",
            };
            match token.text {
                "(" | "[" => depth += 1,
                ")" | "]" => depth = depth.saturating_sub(1),
                _ => {}
            }
            spans.push(Span {
                role,
                text: token.text,
                start: token.start,
                end: token.end().column,
                statement: first.start.line,
            });
        }
    }
    spans.sort_by_key(|span| span.start);
    let parsed = parse_lines(kind, &mut lines);
    (spans, diagnostics(kind, &parsed, project))
}

/// Check a parsed command or function file without lexing it again.
/// Pass the file kind used by the parser. No project defers external names.
pub fn diagnostics(
    kind: FileKind,
    parsed: &Parsed<'_>,
    project: Option<&Project>,
) -> Vec<CommandError> {
    match kind {
        FileKind::Function => functions::check_document(parsed, project),
        FileKind::Command => semantic::check(parsed, project),
    }
}
