//! Logical lines for both command and function files (language.md 2 and 8).
//!
//! A header, a statement in its body and a closing `end` each get their own
//! line. Even on an error, the next statement starts with a fresh token list.

mod scan;

/// Read a single signed number for `num()`, using the literal syntax.
pub fn parse_number(text: &str) -> Option<f64> {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    match unsigned {
        "nan" => Some(f64::NAN),
        "inf" => Some(if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }),
        _ if unsigned.as_bytes().first()?.is_ascii_digit()
            && scan::number(unsigned) == (unsigned.len(), Ok(TokenKind::Number)) =>
        {
            text.parse().ok()
        }
        _ => None,
    }
}

/// One-based source position before joining continuation lines.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Position {
    /// Physical line number.
    pub line: usize,
    /// Column in Unicode code points, excluding the initial BOM.
    pub column: usize,
}

/// A code from spec/errors.json and its location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    /// Stable identifier, such as `E1005`.
    pub code: &'static str,
    /// The position defined by the code's `at` field.
    pub at: Position,
}

/// The lexical classes used by the parser.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    /// A name, keyword or command. The parser uses the spelling and context.
    Word,
    /// An unsigned, finite binary64 literal.
    Number,
    /// A number with its unit.
    Length,
    /// Six or eight hex digits after a hash.
    Color,
    /// A quoted string, including any doubled quotes.
    String,
    /// An operator or punctuation mark.
    Symbol,
    /// A malformed token, retained for recovery.
    Invalid,
}

/// A token in the original source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token<'a> {
    /// Lexical class.
    pub kind: TokenKind,
    /// Exact spelling, without surrounding space or comments.
    pub text: &'a str,
    /// First character of this token.
    pub start: Position,
}

impl Token<'_> {
    /// The position just past this token, for errors at the end of a statement.
    pub fn end(&self) -> Position {
        Position {
            line: self.start.line,
            column: self.start.column + self.text.chars().count(),
        }
    }
}

/// One statement or block delimiter, after joining continuation lines.
#[derive(Debug, Default)]
pub struct LogicalLine<'a> {
    /// Depth of the first physical line in spaces. A tab in the indentation
    /// gives E1002 and the line uses the current block depth for recovery.
    pub indent: usize,
    /// The consecutive `///` lines immediately before an `fn`, including the slashes.
    pub documentation: Vec<(Position, &'a str)>,
    /// Tokens in reading order. An invalid byte can leave this list empty.
    pub tokens: Vec<Token<'a>>,
    /// First lexical error. The parser may find an earlier syntax error.
    pub error: Option<Diagnostic>,
}

impl LogicalLine<'_> {
    fn first(&self) -> Option<&str> {
        self.tokens.first().map(|token| token.text)
    }
}

/// The result of lexing a file, including any statements after a bad one.
#[derive(Debug, Default)]
pub struct Lexed<'a> {
    /// One entry per logical line, excluding comments and blanks.
    pub lines: Vec<LogicalLine<'a>>,
    /// Errors independent of statements, including unmatched block
    /// delimiters and bad bytes in comment-only lines.
    pub layout_errors: Vec<Diagnostic>,
}

impl Lexed<'_> {
    /// All lexical and layout errors in reading order.
    pub fn errors(&self) -> Vec<Diagnostic> {
        let mut errors = self.layout_errors.clone();
        errors.extend(self.lines.iter().filter_map(|line| line.error));
        errors.sort_by_key(|error| error.at);
        errors
    }
}

struct Block {
    at: Position,
    indent: usize,
}

/// Tokenize a file without changing line endings or replacing invalid bytes.
pub fn lex(source: &[u8]) -> Lexed<'_> {
    lex_with_comments(source, |_, _| {})
}

// The editor needs comment spans. Other consumers can discard them.
pub(crate) fn lex_with_comments<'a>(
    source: &'a [u8],
    mut comment: impl FnMut(Position, &'a str),
) -> Lexed<'a> {
    let source = source.strip_prefix(b"\xef\xbb\xbf").unwrap_or(source);
    let mut result = Lexed::default();
    let mut blocks: Vec<Block> = Vec::new();
    let mut documentation = Vec::new();
    let mut can_continue = false;

    for (index, bytes) in source.split_inclusive(|&b| b == b'\n').enumerate() {
        let bytes = bytes
            .strip_suffix(b"\r\n")
            .or_else(|| bytes.strip_suffix(b"\n"))
            .unwrap_or(bytes);
        let number = index + 1;
        let (text, error) = scan::decode(bytes, number);
        let body = text.trim_start_matches([' ', '\t']);
        let indent = text.len() - body.len();
        let tab = text[..indent].find('\t').map(|column| Diagnostic {
            code: "E1002",
            at: Position {
                line: number,
                column: column + 1,
            },
        });
        let start = Position {
            line: number,
            column: indent + 1,
        };

        // Even a malformed comment must leave the previous statement open.
        // A line starting with a bad byte has no text, but is not blank.
        let blank = body.is_empty() && error.is_none();
        if blank || body.starts_with("//") {
            if !blank {
                comment(start, body);
            }
            result.layout_errors.extend(tab);
            result.layout_errors.extend(error);
            if tab.is_none() && error.is_none() && body.starts_with("///") {
                documentation.push((start, body));
            } else {
                documentation.clear();
            }
            if blank {
                can_continue = false;
            }
            continue;
        }

        let mut line = scan::tokens(body, start, error, &mut comment);
        let opens = line.first() == Some("for");
        let closes = line.first() == Some("end");
        // A bad byte, bare CR or unclosed string can hide the final "do".
        // Resume at the first body statement instead of consuming its tokens.
        let ends_header = error.is_some()
            || line.tokens.iter().any(|token| {
                token.text == "do"
                    || (token.kind == TokenKind::Invalid && token.text.starts_with('"'))
            });
        let expected = blocks.last().map_or(0, |block| block.indent + 4);
        if let Some(tab) = tab {
            line.indent = if closes {
                expected.saturating_sub(4)
            } else {
                expected
            };
            line.error = Some(tab);
        }

        // A tab has no valid indentation depth. Keep a possible continuation
        // attached to its statement so it does not also appear to end early.
        let tabbed_statement =
            tab.is_some() && matches!(line.first(), Some("fn" | "array" | "let" | "for"));
        if can_continue
            && !closes
            && !tabbed_statement
            && let Some(previous) = result.lines.last_mut()
            && (tab.is_some() || indent > previous.indent)
        {
            previous.tokens.extend(line.tokens);
            previous.error = previous.error.or(line.error);
            can_continue = previous.first() != Some("for") || !ends_header;
            documentation.clear();
            continue;
        }

        // Find blocks even when the header or a body statement has an error.
        let delimiter = Block {
            at: start,
            indent: line.indent,
        };
        let matched_end = closes && close_block(&delimiter, &mut blocks, &mut result.layout_errors);
        // Do not replace a decoding error at the very first non-space byte.
        if !matched_end && tab.is_none() && !body.is_empty() && indent != expected {
            line.error = Some(Diagnostic {
                code: "E1001",
                at: start,
            });
        }

        if line.first() == Some("fn") {
            line.documentation = std::mem::take(&mut documentation);
        }
        documentation.clear();
        if opens {
            blocks.push(delimiter);
        }
        // Leave any text after "do" on the header for the parser (E2012).
        can_continue = !closes && !(opens && ends_header);
        result.lines.push(line);
    }

    for Block { at, .. } in blocks {
        result.layout_errors.push(Diagnostic { code: "E1010", at });
    }
    result
}

// If an inner end is missing, an outer end still closes its own block.
fn close_block(end: &Block, blocks: &mut Vec<Block>, errors: &mut Vec<Diagnostic>) -> bool {
    let Some(index) = blocks
        .iter()
        .rposition(|opener| opener.indent == end.indent)
    else {
        errors.push(Diagnostic {
            code: "E1009",
            at: end.at,
        });
        return false;
    };
    for Block { at, .. } in blocks.drain(index + 1..) {
        errors.push(Diagnostic { code: "E1010", at });
    }
    blocks.pop();
    true
}
