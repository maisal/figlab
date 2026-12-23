use super::{Diagnostic, LogicalLine, Position, Token, TokenKind};

// Stop at the first bad byte or bare CR, even inside a string or comment.
// Keep the valid prefix so a block delimiter is still visible.
pub(super) fn decode(bytes: &[u8], line: usize) -> (&str, Option<Diagnostic>) {
    let (text, code) = match str::from_utf8(bytes) {
        Ok(text) => (text, None),
        Err(error) => (
            str::from_utf8(&bytes[..error.valid_up_to()]).unwrap(),
            Some("E1004"),
        ),
    };
    let (text, code) = match text.split_once('\r') {
        Some((prefix, _)) => (prefix, Some("E1003")),
        None => (text, code),
    };
    let error = code.map(|code| Diagnostic {
        code,
        at: Position {
            line,
            column: text.chars().count() + 1,
        },
    });
    (text, error)
}

pub(super) fn tokens<'a>(
    mut rest: &'a str,
    mut start: Position,
    truncated: Option<Diagnostic>,
    comment: &mut impl FnMut(Position, &'a str),
) -> LogicalLine<'a> {
    let mut line = LogicalLine {
        indent: start.column - 1,
        ..LogicalLine::default()
    };
    while !rest.is_empty() && !rest.starts_with("//") {
        let (len, result) = next(rest);
        let (text, tail) = rest.split_at(len);
        let kind = match result {
            Ok(kind) => kind,
            // A bad byte can cut a quoted string short. Report the byte.
            Err("E1007") if truncated.is_some() => TokenKind::Invalid,
            Err(code) => {
                line.error.get_or_insert(Diagnostic { code, at: start });
                TokenKind::Invalid
            }
        };
        let token = Token { text, start, kind };
        rest = tail.trim_start_matches(' ');
        start = token.end();
        start.column += tail.len() - rest.len();
        line.tokens.push(token);
    }
    if !rest.is_empty() {
        comment(start, rest);
    }
    line.error = line.error.or(truncated);
    line
}

// Return the byte length even on failure. Keep scanning to find "do" after
// a malformed expression and avoid joining the body to the header.
fn next(text: &str) -> (usize, Result<TokenKind, &'static str>) {
    let bytes = text.as_bytes();
    match bytes[0] {
        b'a'..=b'z' | b'A'..=b'Z' => {
            let len = word_len(bytes);
            (
                len,
                if len > 255 {
                    Err("E1008")
                } else {
                    Ok(TokenKind::Word)
                },
            )
        }
        b'0'..=b'9' => number(text),
        b'.' if bytes.get(1).is_some_and(u8::is_ascii_digit) => {
            (1 + digits(&bytes[1..]), Err("E1005"))
        }
        b'#' => {
            let len = 1 + word_len(&bytes[1..]);
            if matches!(len, 7 | 9) && bytes[1..len].iter().all(u8::is_ascii_hexdigit) {
                (len, Ok(TokenKind::Color))
            } else {
                (len, Err("E1006"))
            }
        }
        b'"' => {
            let mut pos = 1;
            while let Some(offset) = text[pos..].find('"') {
                pos += offset + 1;
                if bytes.get(pos) != Some(&b'"') {
                    return (pos, Ok(TokenKind::String));
                }
                pos += 1;
            }
            (bytes.len(), Err("E1007"))
        }
        b'\t' => (1, Err("E1002")),
        b'.' if bytes.starts_with(b"..") => (2, Ok(TokenKind::Symbol)),
        b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'!' | b'=' if bytes.get(1) == Some(&b'=') => {
            (2, Ok(TokenKind::Symbol))
        }
        b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'=' | b'^' | b'.' | b',' | b'|' | b'('
        | b')' | b'[' | b']' => (1, Ok(TokenKind::Symbol)),
        _ => (text.chars().next().unwrap().len_utf8(), Err("E1003")),
    }
}

fn word_len(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_')
        .count()
}

fn digits(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|b| b.is_ascii_digit()).count()
}

pub(super) fn number(text: &str) -> (usize, Result<TokenKind, &'static str>) {
    let bytes = text.as_bytes();
    let mut end = digits(bytes);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1) != Some(&b'.') {
        let fraction = digits(&bytes[end + 1..]);
        if fraction == 0 {
            return (end + 1, Err("E1005"));
        }
        end += 1 + fraction;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        end += 1;
        if matches!(bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        let exponent = digits(&bytes[end..]);
        if exponent == 0 {
            return (end, Err("E1005"));
        }
        end += exponent;
    }

    if bytes.get(end) == Some(&b'.')
        && !bytes
            .get(end + 1)
            .is_some_and(|b| *b == b'.' || b.is_ascii_digit())
    {
        return (end + 1, Err("E1005"));
    }
    if !text[..end].parse::<f64>().is_ok_and(f64::is_finite) {
        return (end, Err("E1005"));
    }
    if bytes.get(end).is_some_and(u8::is_ascii_alphabetic) {
        let tail = end + word_len(&bytes[end..]);
        return match &text[end..tail] {
            "mm" | "cm" | "in" | "pt" => (tail, Ok(TokenKind::Length)),
            _ => (tail, Err("E1005")),
        };
    }
    (end, Ok(TokenKind::Number))
}
